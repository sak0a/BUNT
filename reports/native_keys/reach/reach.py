"""Read a single BUNT pass-recorder index. No sidecar access or route inference."""
import argparse
import json
from pathlib import Path
import re

TARGETS = {
    'trees': ('8f690b0f5dbbce02', '271a87c54ac648a5'),
    'water': ('9bfc2a16c35cb95b', '6590393ed93ff071'),
    'water_alternate': ('9bfc2a16c35cb95b', '8a5351822b1a4929'),
}
LIMIT = 64 << 20
NUM = r'(?:0|[1-9][0-9]{0,19})'
FRAME = re.compile(rf'frame ({NUM}) flips (?:-|{NUM}(?:,{NUM})*) present (?:-|{NUM}) host-present (?:-|{NUM})')
EXEC = re.compile(rf'exec ({NUM}) frame ({NUM}) submission ({NUM}) list-in-submission ({NUM}) '
                  rf'list ({NUM}) pos ({NUM}) recorded-at-frame ({NUM}) program (\S+) what (.+)')
COUNTED = re.compile(rf'counted (\S+) ({NUM}) submissions ({NUM})\.\.({NUM})')
INDIRECT = re.compile(rf'indirect kind 10 max ({NUM}) stride ({NUM}) at 0x[0-9a-f]{{1,16}}')
HASH = r'[0-9a-f]{16}'
STAGES = re.compile(rf'(?:(mesh|vertex):({HASH})(?:,pixel:({HASH}))?|compute:({HASH}))')


def require(ok, message):
    if not ok:
        raise ValueError(message)


def number(s, width=64):
    n = int(s)
    require(n < 1 << width, 'numeric overflow')
    return n


def summary(watched):
    return dict(watched=watched, frames_with_records=0, records=0,
                direct_commands=0, direct_zero_x=0, direct_groups_requested=0,
                indirect_commands=0, indirect_zero_limit=0, indirect_record_limit_sum=0, count_only_records=0)


def parse(lines, span=None):
    require(len(lines) >= 5 and re.fullmatch(r'# pass record: (ring save|continuous recording); .+', lines[0]),
            'expected one pass record index')
    require(lines[1].startswith('# watched: ') and lines[2].startswith('# lines: frame ') and
            'counted <program> <count> submissions <first>..<last>' in lines[2] and
            lines[3].startswith('# files: '), 'missing or unsupported index headers')
    entries = lines[1].removeprefix('# watched: ').split(' ')
    require(all(re.fullmatch(r'[0-9a-f]{8}(?:[0-9a-f]{8})?(?::c)?', s) for s in entries),
            'invalid watch prefix')
    watch = tuple(s.split(':')[0] for s in entries)
    def watched(hashes):
        return any(h and h.startswith(watch) for h in hashes)

    if span is not None:
        require(0 < span[0] <= span[1] < 1 << 64, 'invalid submission-frame selection')
    pairs = {key: summary(watched(ids)) for key, ids in TARGETS.items()}
    names = {value:key for key, value in TARGETS.items()}
    seen_ids, seen_positions, hosts = set(), set(), {}
    frame = selected = matching_frames = mesh_records = 0
    first = last = previous = None
    for n, line in enumerate(lines[4:], 5):
        if m := FRAME.fullmatch(line):
            frame = number(m[1])
            require(frame > 0 and (previous is None or frame > previous), f'frame order at line {n}')
            previous = frame
            include = span is None or span[0] <= frame <= span[1]
            counted, seen = set(), set()
            detail = False
            prior_position = None
            if include:
                selected += 1
                if first is None:
                    first = frame
                last = frame
            continue
        require(frame, 'missing frame header')
        # Payload descriptions can contain addresses and filenames. Neither open nor emit them.
        if line.startswith(('  copy ', '  constants place ')):
            require(detail, f'orphan payload at line {n}')
            continue
        if m := EXEC.fullmatch(line):
            require(not counted, f'execution follows counted records at line {n}')
            ident, owner, sub, index, host, pos, recorded = map(number, m.groups()[:7])
            require(owner == frame and 0 < recorded <= frame and ident > 0, f'wrong execution frame or ID at line {n}')
            require(index < 2**32 and pos < 2**32, f'invalid list position at line {n}')
            place = sub, index, pos
            require(ident not in seen_ids and place not in seen_positions, f'duplicate execution at line {n}')
            require(hosts.setdefault((sub, index), host) == host, f'list ID mismatch at line {n}')
            require(prior_position is None or prior_position < place, f'execution order at line {n}')
            prior_position = place
            seen_ids.add(ident)
            seen_positions.add(place)
            program, command = m[8], m[9]
            detail = True
            amount = 1
            if re.fullmatch(r'clear:0x[0-9a-f]{1,16}', program):
                detail = False
                continue
        elif m := COUNTED.fullmatch(line):
            program, command = m[1], None
            amount = number(m[2])
            require(program not in counted and amount and number(m[3]) <= number(m[4])
                    and (amount != 1 or m[3] == m[4]),
                    f'invalid count summary at line {n}')
            counted.add(program)
            detail = False
        else:
            raise ValueError(f'unrecognized record at line {n}')
        stage = STAGES.fullmatch(program)
        require(stage and watched(stage.groups()[1:]), f'unsupported or unwatched program at line {n}')
        if stage[1] != 'mesh':
            if command is not None:
                other = ('dispatch ', 'indirect kind 2 ') if stage[4] else (
                    'draw ', 'indexed ', 'indirect kind 0 ', 'indirect kind 1 ')
                require(command.startswith(other), f'stage mismatch at line {n}')
            continue
        if command is None:
            kind, x = 'counted', None
        elif m := re.fullmatch(rf'mesh ({NUM})', command):
            kind, x = 'direct', number(m[1], 16)
        elif m := INDIRECT.fullmatch(command):
            kind, x = 'indirect', number(m[1], 32)
            stride = number(m[2], 32)
            require(stride >= 12 and stride % 4 == 0, f'invalid mesh stride at line {n}')
        else:
            raise ValueError(f'unrecognized mesh command at line {n}')
        if not include:
            continue
        mesh_records += amount
        key = names.get((stage[2], stage[3]))
        if key is None:
            continue
        p = pairs[key]
        if key not in seen:
            p['frames_with_records'] += 1
            matching_frames += int(not seen)
            seen.add(key)
        p['records'] += amount
        if kind == 'direct':
            p['direct_commands'] += 1
            p['direct_groups_requested'] += x
            p['direct_zero_x'] += int(x == 0)
        elif kind == 'indirect':
            p['indirect_commands'] += 1
            p['indirect_zero_limit'] += int(x == 0)
            p['indirect_record_limit_sum'] += x
        else:
            p['count_only_records'] += amount
    require(selected and (span is None or selected == span[1]-span[0]+1), 'missing selected frame header')
    for p in pairs.values():
        if not p['watched']:
            p.clear()
            p['watched'] = False
    return dict(first_submission_frame=first, last_submission_frame=last, selected_frame_headers=selected,
                missing_interior_headers=last-first+1-selected, frames_with_any_target_record=matching_frames,
                observed_mesh_program_records=mesh_records, targets=pairs, city_membership=None,
                total_native_groups=None, useful_pairs=None, saved_work=None)


def read(path, span=None):
    require(path.is_file(), 'missing regular index file')
    with path.open('rb') as f:
        raw = f.read(LIMIT+1)
    require(len(raw) <= LIMIT and raw.endswith(b'\n') and b'\x00' not in raw and
            raw.count(b'\n') <= 500_000,
            'oversized or incomplete index')
    lines = raw.decode('utf-8').replace('\r\n', '\n').split('\n')[:-1]
    require(all(0 < len(s) <= 65536 and '\r' not in s for s in lines), 'bad line framing')
    return parse(lines, span)


def with_screen(result, lines):
    """Bound observed submission records for the two original pairs under the screened profile."""
    failures = {'capacity', 'signature', 'module', 'control flow', 'memory or phi',
                'initialization', 'column', 'duplicate position', 'unsupported call',
                'position', 'primitive', 'owner'}
    unknown = {f'unknown ({x})' for x in ('missing', 'translation failed', 'no mesh',
                                         'multiple mesh finalizations')}
    profile = 'mesh-profile v1 703aff4 rdna4 16716287 wave32 default-counts'
    require([s for s in lines if s.startswith('mesh-profile ')] == [profile],
            'expected one completed matching profile')
    labels = {}
    for line in lines:
        if not line.startswith('mesh-screen '):
            continue
        _, name, label = line.split(' ', 2)
        require(name in ('trees', 'water') and name not in labels, 'unexpected or repeated screen')
        require(label in failures | unknown | {'structural candidate only'}, 'unsupported screen')
        labels[name] = label
    require(len(labels) == 2, 'missing mesh screen')
    for name, label in labels.items():
        p = result['targets'][name]
        p['profile_screen'] = label
        ceiling = None
        if p['watched']:
            # A count-only command may be direct or indirect. Leave it in.
            ceiling = 0 if label in failures else (
                p['records'] - p['direct_zero_x'] - p['indirect_zero_limit'])
        p['possible_records_at_most'] = ceiling
    return result


if __name__ == '__main__':
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('index', type=Path)
    cli.add_argument('--frames', nargs=2, type=int, metavar=('FIRST', 'LAST'),
                     help='inclusive submission-frame labels from the same capture')
    cli.add_argument('--screen', type=Path, help='one matching run.py --cache stdout log')
    args = cli.parse_args()
    try:
        result = read(args.index, args.frames)
        if args.screen:
            with args.screen.open('rb') as f:
                data = f.read(1_048_577)
            require(len(data) <= 1_048_576, 'oversized mesh screen')
            with_screen(result, data.decode('utf-8').splitlines())
    except (OSError, UnicodeError):
        cli.error('cannot read UTF-8 input')
    except ValueError as exc:
        cli.error(str(exc))
    print(json.dumps(result, indent=2))
