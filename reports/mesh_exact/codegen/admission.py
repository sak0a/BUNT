"""Try two conservative exclusions on top of stock exact in scratch only."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess as sp

from run import ROOT, prepare, emit, require


def build(out):
    prepare(out)
    src = out / "crates/jaxe-shader/src/emit"
    fixture = src/"exact_fixture.rs"
    text = fixture.read_text()
    original = "compile(&words, threads, threads, lds)"
    extra = '        emit("main", threads, 0);'
    require(text.count(original) == text.count(extra) == 1, "review fixture")
    fixture.write_text(text.replace(original,
        'compile(&words, threads, if name == "wide" { 2*threads } else { threads }, lds)')
        .replace(extra, extra+'\n        emit("wide", threads, 0);'))
    path = src/"lower.rs"
    old = "                && let [a] = alloc[..]"
    text = path.read_text()
    require(text.count(old) == 1, "review admission")
    path.write_text(text.replace(old, old+"""
                && ms.max_primitives <= ms.threads
                && p.blocks[a].insts.iter().filter(|i| i.name() == "s_sendmsg").count() == 1"""))
    emit(out, "filtered")


def verify(out, main, wide):
    result = []
    for shape in ("main", "wide", "duplicate", "masked", "missing", "existing", "full",
                  "uniform", "two_barriers", "request_export"):
        for n in (32, 64, 128):
            name = f"{shape}-{n}.dxil"
            dest = out/"filtered"/name
            sp.run(["dxv", dest], check=True, stdout=sp.DEVNULL)
            target = wide if shape == "wide" else main
            ref = f"main-{n}.dxil" if shape == "wide" else name
            fixed = (target/"base"/ref).read_bytes()
            exact = (target/"exact"/ref).read_bytes()
            excluded = shape in ("wide", "duplicate")
            data = dest.read_bytes()
            require(data == (fixed if excluded else exact), f"unexpected change {name}")
            require(not excluded or exact != fixed, f"inactive control {name}")
            result.append(dict(shape=shape, threads=n, newly_fixed=excluded,
                               sha256=hashlib.sha256(data).hexdigest()))
    (out/"admission.json").write_text(json.dumps(result, indent=2)+"\n")
    print(len(result), "validated,", sum(r["newly_fixed"] for r in result), "new fixed fallbacks")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path)
    cli.add_argument("main", type=Path)
    cli.add_argument("wide", type=Path)
    cli.add_argument("--check-only", action="store_true")
    args = cli.parse_args()
    target = args.out.resolve()
    require(not target.is_relative_to(ROOT), "use external scratch")
    if not args.check_only:
        build(target)
    verify(target, args.main, args.wide)
