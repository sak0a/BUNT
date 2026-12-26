"""Export identities from one metadata-only pass recorder index. Never open payloads."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import re

# Use the existing reader's frame, command, watch and duplicate checks.
_reader = Path(__file__).resolve().parents[1] / 'reach/reach.py'
_spec = importlib.util.spec_from_file_location('mesh_reach', _reader)
reach = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(reach)
require = reach.require

WATCH = '8f690b0f5dbbce02:c,9bfc2a16c35cb95b:c'
PAIRS = {f'mesh:{mesh},pixel:{pixel}': name for name,(mesh,pixel) in reach.TARGETS.items()}


def collect(path: Path, span=None, digest=None):
    """Identify recorder entries, without inferring a route or GPU completion."""
    require(path.is_file(), 'missing regular index')
    with path.open('rb') as src:
        raw = src.read(reach.LIMIT+1)
    require(len(raw) <= reach.LIMIT and raw.endswith(b'\n') and b'\0' not in raw
            and raw.count(b'\n') <= 500_000, 'oversized or incomplete index')
    sha = hashlib.sha256(raw).hexdigest()
    require(span is None or digest is not None, 'frame selection needs an index digest')
    require(digest is None or digest == sha, 'wrong index digest')
    lines = raw.decode('utf-8').replace('\r\n','\n').split('\n')[:-1]
    require(all(0 < len(s) <= 65536 and '\r' not in s for s in lines), 'bad line framing')
    report = reach.parse(lines, span)
    start = re.fullmatch(r'# pass record: continuous recording; from frame ('+reach.NUM+r')', lines[0])
    require(start and lines[1] == '# watched: '+WATCH.replace(',', ' '), 'wrong capture profile')
    require(not any(line.startswith(('counted ', '  copy ', '  constants ')) for line in lines),
            'count-only or payload rows present, use the aggregate reader')
    commands = []
    # A fresh host list ID must identify one pending vector. Its positions
    # include clears and watched non-target commands, before pair filtering.
    lists = {}
    previous = int(start[1])-1
    for line in lines[4:]:
        if header := reach.FRAME.fullmatch(line):
            frame = int(header[1])
            require(frame == previous+1 and re.search(r' present [0-9]+ host-present [0-9]+$', line),
                    'missing or incomplete continuous frame')
            previous = frame
            continue
        m = reach.EXEC.fullmatch(line)
        require(m, 'missing execution identity')
        ident, owner, sub, index, host, pos, recorded = map(int, m.groups()[:7])
        require(host and sub and recorded <= owner, 'invalid list identity or frame')
        require(lists.get(host, (sub,index,0)) == (sub,index,pos), 'list reuse or position gap')
        lists[host] = sub,index,pos+1
        if m[8] not in PAIRS or (span and not span[0] <= owner <= span[1]):
            continue
        pair = PAIRS[m[8]]
        mesh, pixel = reach.TARGETS[pair]
        indirect = reach.INDIRECT.fullmatch(m[9])
        commands.append(dict(exec_id=ident, submission_frame=owner, recording_frame=recorded,
                             submission=sub, list_in_submission=index, list_id=host, pos=pos,
                             pair=pair, mesh=mesh, pixel=pixel,
                             kind='indirect' if indirect else 'direct',
                             groups_x=None if indirect else int(m[9].split()[1]),
                             max_records=int(indirect[1]) if indirect else None,
                             stride_bytes=int(indirect[2]) if indirect else None))
    require(len(commands) == sum(p['records'] for p in report['targets'].values()),
            'disagreement with aggregate reader')
    return dict(schema='mesh-commands-v1', index_sha256=sha, commands=commands,
                selected=report, actual_pipeline_variant=None, render_state=None,
                completed_draws=None, capture_complete=None)


if __name__ == '__main__':
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('index', type=Path)
    cli.add_argument('--index-sha256', help='SHA-256 of the unmodified index bytes')
    cli.add_argument('--frames', type=int, nargs=2, metavar=('FIRST','LAST'),
                     help='inclusive submission-frame labels, requires --index-sha256')
    opts = cli.parse_args()
    try:
        result = collect(opts.index, opts.frames, opts.index_sha256)
    except (OSError, UnicodeError):
        cli.error('cannot read UTF-8 index')
    except ValueError as exc:
        cli.error(str(exc))
    print(json.dumps(result, separators=(',', ':')))
