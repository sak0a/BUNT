"""Reconstitute only make.rs from the published #43 diff in a temporary directory."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile

from check import BEFORE

ROOT = Path(__file__).resolve().parents[2]
BASE = "703aff4925589195a9a1145e29b9709be2002028"
DIFF = "989ed079f41bfdfe728f478887cfd09e56eb61dc743a929068e30163057b737c"
FILE = "crates/jaxe-gpu/src/pipeline/make.rs"


def original(report):
    fence = "````"
    text = report.read_text(encoding="utf-8").split(fence+"diff\n", 1)
    if len(text) != 2 or "\n"+fence not in text[1]:
        raise ValueError("missing #43 diff")
    rows = text[1].split("\n"+fence, 1)[0].split("\n")
    patch = "".join((line or " ")+"\n" for line in rows).encode()
    if hashlib.sha256(patch).hexdigest() != DIFF:
        raise ValueError("diff changed")
    with tempfile.TemporaryDirectory() as work:
        path = Path(work)/FILE
        path.parent.mkdir(parents=True)
        path.write_bytes(subprocess.check_output(["git", "show", f"{BASE}:{FILE}"], cwd=ROOT))
        subprocess.run(["git", "apply", "--include="+FILE, "-"], input=patch, cwd=work, check=True)
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != BEFORE:
            raise ValueError("unexpected make.rs")
        return data


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("preload_md", type=Path)
    p.add_argument("out", type=Path)
    args = p.parse_args()
    if args.out.resolve().is_relative_to(ROOT):
        p.error("choose a new path outside the repository")
    data = original(args.preload_md)
    with args.out.open("xb") as f:
        f.write(data)
