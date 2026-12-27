"""Survey a private, pre-existing RenderDoc capture without shader substitution."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile

JOB = 'JAXE_PRIVATE_QUAD_CENSUS'


def digest(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(4 << 20), b''):
            h.update(chunk)
    return h.hexdigest()


def label(path, sha):
    if path is None:
        return None
    data = json.loads(path.read_text(encoding='utf-8'))
    frame, meters = data['submission_frame'], data['route_m']
    if (sha != data['capture_sha256'] or type(frame) is not int or frame <= 0
            or type(meters) not in (int, float) or not math.isfinite(meters) or meters < 0):
        raise ValueError('capture or label mismatch')
    return dict(submission_frame=frame, route_m=meters, city=600 <= meters < 1200)


def survey(rd, job):
    sys.path.insert(0, job['tools'])
    from census import measure
    from pattern import disassemble

    cap = rd.OpenCaptureFile()
    c = None
    try:
        if cap.OpenFile(job['capture'], '', None) != rd.ResultCode.Succeeded:
            raise RuntimeError('cannot open capture')
        result, c = cap.OpenCapture(rd.ReplayOptions(), None)
        if result != rd.ResultCode.Succeeded:
            raise RuntimeError('cannot replay capture')
        data = measure(rd, c, lambda raw: disassemble(raw, job['dxc'], job['work']), job['count'])
        data.update(renderdoc=rd.GetVersionString(),
                    revision=rd.GetCommitHash() if hasattr(rd, 'GetCommitHash') else None)
        return data
    finally:
        if c is not None:
            c.Shutdown()
        cap.Shutdown()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('capture', type=Path)
    parser.add_argument('--label', type=Path)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--qrenderdoc', type=Path, required=True)
    parser.add_argument('--dxc', type=Path, required=True)
    parser.add_argument('--count', action='store_true', help='opt into hardware queries, see README')
    args = parser.parse_args()
    root = Path(__file__).resolve()
    dest = args.output.resolve()
    if args.output.exists() or dest.is_relative_to(root.parents[3]) or not dest.parent.is_dir():
        parser.error('choose a new output file in a private directory outside the checkout')
    sha = digest(args.capture)
    route = label(args.label, sha)
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        result = Path(tmp)/'survey.json'
        job = dict(tools=str(root.parent), capture=str(args.capture.resolve(strict=True)), work=tmp,
                   result=str(result), dxc=str(args.dxc.resolve(strict=True)), count=args.count)
        subprocess.run([args.qrenderdoc.resolve(strict=True), '--python', str(root)],
                       env={**os.environ, JOB: json.dumps(job), 'PYTHONDONTWRITEBYTECODE': '1'},
                       check=True, timeout=1800)
        if not result.is_file() or digest(args.capture) != sha:
            raise RuntimeError('replay incomplete or capture changed')
        report = json.loads(result.read_text(encoding='utf-8'))
        if 'error' in report:
            raise RuntimeError(report['error'])
        report.update(schema='quad-census-v1', capture_sha256=sha, route=route)
        with args.output.open('x', encoding='utf-8') as out:
            json.dump(report, out, indent=2, allow_nan=False)
            out.write('\n')
        print('Private report SHA-256', digest(args.output))


def worker():
    sys.dont_write_bytecode = True
    # As in #37, prevent ordinary script errors from leaving the replay UI open.
    try:
        job = json.loads(os.environ[JOB])
        try:
            import renderdoc as rd
            report = survey(rd, job)
        except Exception as exc:
            report = dict(error=f'{type(exc).__name__} in capture survey: {exc}')
        with open(job['result'], 'x', encoding='utf-8') as out:
            json.dump(report, out, allow_nan=False)
    except Exception:
        raise SystemExit(1) from None
    raise SystemExit(0)


if 'pyrenderdoc' in globals() and os.environ.get(JOB):
    worker()
elif __name__ == '__main__':
    main()
