"""Phase accounting shared by the software experiment and private timestamp importer."""


def require(ok, message):
    if not ok:
        raise ValueError(message)


def compare(spans):
    """Use matched phase boundaries. Positive saved time favors the new path."""
    require(len(spans) == 8, 'two ABBA blocks required')
    blocks = []
    for i in (0, 4):
        phases = []
        for t in spans[i:i+4]:
            require(len(t) == 5 and all(type(v) is int and 0 <= v < (1 << 64) for v in t)
                    and all(x < y for x, y in zip(t, t[1:])), 'invalid clock')
            total = t[4]-t[0]
            drawn = t[3]-t[2]
            phases.append((drawn, total-drawn, total))
        draw, setup, net = [(a-b-c+d)/2 for a, b, c, d in zip(*phases)]
        blocks.append(dict(draw_saved_ns=draw, setup_premium_ns=-setup, net_saved_ns=net))
    return blocks


def import_measurements(path, survey_hash, review_hash, epochs):
    """Import externally measured whole epochs with the same four phase boundaries."""
    import json
    import re
    data = json.loads(path.read_bytes())
    require(data['kind'] == 'private-quad-timestamps-v1' and epochs and
            data['report_sha256'] == survey_hash and data['review_sha256'] == review_hash,
            'unexpected timing inputs')
    cases = data['epochs']
    require(len(cases) == len(epochs), 'missing timing epochs')
    result = []
    for case, epoch in zip(cases, epochs):
        require(case['events'] == epoch['events'], 'changed timing scope')
        rows = case['runs']
        require([r['arm'] for r in rows] == list('ABBAABBA'), 'unbalanced timestamp order')
        # Human review and digest production happen separately, outside timed ranges.
        for key in ('context_sha256', 'parity_sha256'):
            hashes = {r[key] for r in rows}
            require(len(hashes) == 1 and re.fullmatch('[0-9a-f]{64}', hashes.pop()),
                    'unmatched context or output evidence')
        require(all(r['variant_bound'] is True and r['complete_span'] is True for r in rows),
                'unconfirmed variant or incomplete measurement')
        blocks = compare([r['relative_ns'] for r in rows])
        result.append(dict(events=case['events'], blocks=blocks,
                           positive_in_both=all(b['net_saved_ns'] > 0 for b in blocks)))
    return result
