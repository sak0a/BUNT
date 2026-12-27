"""How much whole-event time would a private stencil epoch need to save?"""
import argparse
from collections import Counter
import hashlib
import json
import sys
from pathlib import Path

from census import stencil
from pattern import require

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/"setup"))
from intervals import import_measurements

GATES = {'guest_early_proved', 'ordinary_opaque', 'query_and_predicate_free',
         'no_other_kill_or_side_effect', 'helper_and_derivatives_safe',
         'private_depth_roundtrip_safe', 'uninterrupted_range'}


def natural(v):
    return type(v) is int and v >= 0


def counted(row):
    """No aliasing, substitutions, imputation or pooling of contradictory repeats."""
    if row['alias'] or 'ps' not in row:
        return False
    a, b = row['runs']
    require(natural(row['ps']) and natural(row['samples']) and
            (row['ps'] or not row['samples']) and len(row['ns']) == 2 and
            all(natural(v) and v for v in row['ns']) and
            all(raw == dict(ps=row['ps'], samples=row['samples'], ns=t)
                for raw, t in zip((a, b), row['ns'])), 'inconsistent paired counts')
    return True


def stats(rows, paired):
    good = [r for r in rows if paired and counted(r)]
    return dict(events=len(rows), counted=len(good), missing=len(rows)-len(good),
                ps=sum(r['ps'] for r in good) if good else None,
                passed=sum(r['samples'] for r in good) if good else None,
                event_sums_ns=[sum(r['ns'][i] for r in good) for i in range(2)] if good else None)


def threshold(elapsed, setups, state_changes, pricing):
    """Both observations are baseline, not repetitions of the candidate."""
    if pricing is None:
        return None
    fixed = setups*pricing['roundtrip_ns'] + state_changes*pricing['state_ns']
    return dict(assumed_total_ns=fixed, required_fraction=[fixed/t for t in elapsed],
                exceeds_both_event_sums=fixed >= max(elapsed))


def epoch(rows, pricing):
    first = rows[0]
    surface = first['depth'], first['width'], first['height']
    require(all((r['depth'], r['width'], r['height']) == surface for r in rows),
            'mixed depth resources')
    require(all(b['ordinal'] == a['ordinal']+1 for a, b in zip(rows, rows[1:])),
            'noncontiguous leaf actions')
    if pricing:
        require(surface[1:] == (pricing['width'], pricing['height']), 'pricing extent mismatch')
    states = [(r['pso'], r['stencil']) for r in rows]
    changes = 1 + sum(a != b for a, b in zip(states, states[1:]))
    totals = stats(rows, True)
    ns = totals['event_sums_ns']
    # One D32 import and return using two copies per direction, plus one S8 seed.
    # Logical copy payload only, independent of architecture and bandwidth.
    payload = 17*surface[1]*surface[2]
    return dict(events=[r['event'] for r in rows], width=surface[1], height=surface[2],
                baseline=totals, state_sets=changes,
                bridge_payload_bytes=payload, per_draw_payload_bytes=payload*len(rows),
                one_bridge=threshold(ns, 1, changes, pricing),
                per_draw=threshold(ns, len(rows), len(rows), pricing))


def summarize(report, review=None, pricing=None):
    require(report['schema'] == 'quad-census-v1', 'expected a quad census')
    rows = report['rows']
    by_id = {r['event']: r for r in rows}
    require(len(rows) == len(by_id) and all(natural(i) and i for i in by_id)
            and all(b['ordinal'] > a['ordinal'] for a, b in zip(rows, rows[1:])),
            'invalid capture events')
    paired = report['counters'] == 'paired'
    if paired:
        require(any(counted(r) and r['ps'] and r['samples'] for r in rows),
                'missing positive control')
    masks = [r for r in rows if r['mask'] is not None]
    for r in masks:
        require(natural(r['mask']) and 1 <= r['mask'] <= 14 and
                stencil(r['mask']) == r['stencil'], 'invalid mask state')
    potential = [r for r in masks if not r['blockers']]
    out = dict(route=report['route'], counter_status=report['counters'],
               mesh=stats(rows, paired), partial=stats(masks, paired),
               needs_bias_check=sum(r['verify_dynamic_bias'] for r in potential),
               screened=stats(potential, paired), reviewed=None, epochs=[],
               blockers=dict(Counter(b for r in rows for b in set(r['blockers']))),
               masks={str(m): stats([r for r in masks if r['mask'] == m], paired)
                      for m in sorted(set(r['mask'] for r in masks))})
    if review is None:
        require(pricing is None, 'scenario requires reviewed events')
        return out
    require(paired and review['capture_sha256'] == report['capture_sha256'],
            'missing counters or different capture')
    if pricing is not None:
        require(set(pricing) == {'kind', 'width', 'height', 'roundtrip_ns', 'state_ns'}
                and pricing['kind'] == 'assumption' and
                all(natural(pricing[k]) for k in ('width', 'height', 'roundtrip_ns', 'state_ns'))
                and pricing['roundtrip_ns'] > 0, 'use explicit hypothetical setup costs')
        out['scenario_only'] = pricing
    accepted = []
    previous = -1
    for group in review['epochs']:
        ids = group['events']
        require(type(ids) is list and ids and all(natural(i) and i in by_id for i in ids),
                'unknown event')
        segment = [by_id[i] for i in ids]
        gates = GATES
        if any(r.get('verify_dynamic_bias') for r in segment):
            gates = gates | {'dynamic_bias_absent'}
        require(set(group['proofs']) == gates and
                all(v is True for v in group['proofs'].values()), 'unresolved eligibility')
        require(segment[0]['ordinal'] > previous, 'reused or unordered epoch')
        require(all(r['mask'] is not None and not r['blockers'] and counted(r) for r in segment),
                'ineligible or unmeasured event')
        out['epochs'].append(epoch(segment, pricing))
        accepted.extend(segment)
        previous = segment[-1]['ordinal']
    out['reviewed'] = stats(accepted, paired)
    return out


def evaluate(path, review_path=None, pricing_path=None, timings_path=None):
    raw = path.read_bytes()
    review = None
    if review_path:
        review_bytes = review_path.read_bytes()
        review = json.loads(review_bytes)
        require(review['report_sha256'] == hashlib.sha256(raw).hexdigest(),
                'review for a different report')
    prices = json.loads(pricing_path.read_bytes()) if pricing_path else None
    out = summarize(json.loads(raw), review, prices)
    if timings_path:
        require(review and prices is None, 'timings require a review and no hypothetical prices')
        out['external_measurements'] = import_measurements(
            timings_path, review['report_sha256'], hashlib.sha256(review_bytes).hexdigest(),
            out['epochs'])
    return out


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('survey', type=Path)
    p.add_argument('--review', type=Path)
    mode = p.add_mutually_exclusive_group()
    mode.add_argument('--scenario', type=Path)
    mode.add_argument('--timestamps', type=Path)
    args = p.parse_args()
    print(json.dumps(evaluate(args.survey, args.review, args.scenario, args.timestamps), indent=2, allow_nan=False))
