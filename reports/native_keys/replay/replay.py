"""Private, offline analysis of an existing authorized RenderDoc D3D12 capture."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile

JOB = 'JAXE_PRIVATE_MESH_REPLAY'


def capture_hash(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(4 << 20), b''):
            h.update(chunk)
    return h.hexdigest()


def label(path, digest):
    if path is None:
        return None
    data = json.loads(path.read_text(encoding='utf-8'))
    frame, meters = data['submission_frame'], data['route_m']
    if (data['capture_sha256'] != digest or type(frame) is not int or frame <= 0 or
            type(meters) not in (int, float) or not math.isfinite(meters) or not 600 <= meters < 1200):
        raise ValueError('expected an independently verified label for this city capture')
    return dict(submission_frame=frame, route_m=meters, source='owner-supplied label')


def run_controller(rd, job):
    # In qrenderdoc --python, the directory of this script may not be on sys.path.
    sys.path.insert(0, job['tools'])
    import meter
    manifest, codes = meter.load_bundle(Path(job['bundle']))
    capture = rd.OpenCaptureFile()
    controller = None
    try:
        if capture.OpenFile(job['capture'], '', None) != rd.ResultCode.Succeeded:
            raise RuntimeError('cannot open capture')
        result, controller = capture.OpenCapture(rd.ReplayOptions(), None)
        if result != rd.ResultCode.Succeeded:
            raise RuntimeError('capture replay unsupported')
        report = meter.measure(rd, controller, manifest, codes, job['compare'], job['count'])
        report.update(renderdoc_version=rd.GetVersionString(),
                      renderdoc_commit=rd.GetCommitHash() if hasattr(rd, 'GetCommitHash') else None)
        return report
    finally:
        if controller is not None:
            controller.Shutdown()
        capture.Shutdown()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('capture', type=Path)
    parser.add_argument('bundle', type=Path, help='local trees.json or water.json from bundle.py')
    parser.add_argument('--city-label', type=Path, help='optional owner-supplied capture and route association')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--qrenderdoc', type=Path, required=True, help='path to the local replay executable')
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument('--count', action='store_true',
                       help='query original PS invocations twice, no shader substitution')
    modes.add_argument('--compare', action='store_true',
                        help='opt into replay-only substitution and hardware counters after reviewing prerequisites')
    parser.add_argument('--reviewed-ps', action='store_true',
                        help='confirm independent pixel shader and order-sensitivity review for --compare')
    args = parser.parse_args()
    if args.reviewed_ps != args.compare:
        parser.error('--compare and --reviewed-ps must be used together. See the replay README.')
    if args.output.exists() or not args.output.parent.is_dir():
        parser.error('choose a new private report file in an existing directory')
    digest = capture_hash(args.capture)
    city = label(args.city_label, digest)
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=args.output.resolve().parent) as tmp:
        result = Path(tmp) / 'result.json'
        job = dict(capture=str(args.capture.resolve(strict=True)), tools=str(Path(__file__).resolve().parent),
                   bundle=str(args.bundle.resolve(strict=True)), result=str(result), compare=args.compare, count=args.count)
        subprocess.run([args.qrenderdoc.resolve(strict=True), '--python', str(Path(__file__).resolve())],
                       env={**os.environ, JOB: json.dumps(job)}, check=True, timeout=1800)
        if not result.is_file() or digest != capture_hash(args.capture):
            raise RuntimeError('capture changed or replay did not complete')
        report = json.loads(result.read_text(encoding='utf-8'))
        if 'error' in report:
            raise RuntimeError(report['error'])
        report.update(schema='mesh-replay-v1', capture_sha256=digest, city=city)
        with args.output.open('x', encoding='utf-8') as out:
            json.dump(report, out, indent=2)
            out.write('\n')


def worker():
    # qrenderdoc opens its UI after ordinary Python errors. Always send
    # SystemExit, and communicate failure to the parent via a private file.
    try:
        job = json.loads(os.environ[JOB])
        try:
            import renderdoc as rd
            data = run_controller(rd, job)
        except Exception as exc:
            data = dict(error=f'{type(exc).__name__} during private replay: {exc}')
        payload = json.dumps(data)
        with open(job['result'], 'x', encoding='utf-8') as f:
            f.write(payload)
    except Exception:
        raise SystemExit(1) from None
    raise SystemExit(0)


if 'pyrenderdoc' in globals() and os.environ.get(JOB):
    worker()
elif __name__ == '__main__':
    main()
