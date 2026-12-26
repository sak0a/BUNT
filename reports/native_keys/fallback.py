"""Accepted native mesh with a commuted OR must stay on the compact path.

Run from the checkout root with python3 -B reports/native_keys/fallback.py FRESH_EXTERNAL_DIR.
Use the same offline toolchain as reports/native_keys/run.py. This test patches
only a scratch copy of the test hook. It requires no hardware or private data.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess as sp

import check
import run

# The final reject OR still ranges over the same three guards. Commuting
# its operands preserves the predicate and defeats only the exact suffix.
COMMUTE = b'''
    if std::env::var_os("JAXE_TEST_COMMUTE_GUARD").is_some()
        && let Ok(site) = inspect(s)
    {
        let V::Inst(first) = site.corners[0] else { panic!("expected a guarded corner") };
        let Op::Select(V::Inst(last), _, _) = s.m.insts[first as usize].op
            else { panic!("expected a final reject condition") };
        let Op::Bin(Bin::Or, prior, added) = &mut s.m.insts[last as usize].op
            else { panic!("expected OR") };
        assert_ne!(*prior, *added);
        std::mem::swap(prior, added);
        assert!(inspect(s).is_ok(), "commuted shape must remain eligible");
    }
'''

WITNESS = b'''
    assert!(direct && enabled("JAXE_TEST_EARLY_KEY"), "compact direct path required");
    let moved = enabled("JAXE_TEST_COMMUTE_GUARD");
    assert_eq!(fused, !moved && enabled("JAXE_TEST_LANES_KEY"));
'''


def prepare(out):
    env = run.prepare(out)
    env.update(TMPDIR=str(out), CARGO_PROFILE_TEST_OPT_LEVEL="0")
    path = out / "crates/jaxe-shader/tests/mesh_keys/pass.rs"
    run.attach(path, "a11a49023fb837c31da01fc6a5818fbedae7e9d951e8db104025452713c35c67",
               b"pub(crate) fn apply(s: &mut Shader) {", COMMUTE)
    anchor = b"    let fused = word.is_some();"
    data = path.read_bytes()
    check.require(data.count(anchor) == 1, "recheck fusion witness")
    path.write_bytes(data.replace(anchor, anchor + WITNESS))
    return env


def emit(out, env):
    for policy in (0, 1):
        for case in ("compact", "lanes", "reversed-compact", "reversed-lanes"):
            dest = out / f"{case}-{policy}"
            dest.mkdir()
            flags = dict(JAXE_TEST_COMPACT_KEY="1", JAXE_TEST_EARLY_KEY="1",
                         JAXE_MESH_EDGE_FLAGS=str(policy), JAXE_TEST_MESH_KEY_DIR=str(dest))
            if case.startswith("reversed-"):
                flags["JAXE_TEST_COMMUTE_GUARD"] = "1"
            if case.endswith("lanes"):
                flags["JAXE_TEST_LANES_KEY"] = "1"
            run.test(out, env, "fixture::native_mesh_keys", **flags)


def changed_or(original, modified):
    """Compare disassembled entry bodies only. Exactly one swapped OR."""
    check.require(len(original) == len(modified), "changed entry length")
    changed = [(a, b) for a, b in zip(original, modified) if a != b]
    check.require(len(changed) == 1, "expected exactly one changed entry instruction")
    old, new = changed[0]
    match = re.fullmatch(r"(%\d+ = or i1 )(%\d+), (%\d+)", old)
    check.require(match and new == match[1] + match[3] + ", " + match[2], "wrong IR variation")


def verify(out):
    checked = {}
    records = []
    refused = 0

    def body(path):
        data = path.read_bytes()
        if data not in checked:
            sp.run(["dxv", path], check=True, stdout=sp.DEVNULL)
            dump = sp.check_output(["dxc", "-dumpbin", path], text=True)
            check.require(path.read_bytes() == data, "validator modified input")
            entry = dump.split("define void @main() {")[1].split("\n}")[0]
            checked[data] = [line.strip() for line in entry.splitlines() if line.strip()]
        return data, checked[data]

    for policy in (0, 1):
        dirs = [out / f"{case}-{policy}" for case in
                ("compact", "lanes", "reversed-compact", "reversed-lanes")]
        expected = {f"{case}-{n}-{arm}.dxil" for case in ("plain", "tie", "short", "guarded")
                    for n in (32, 64, 128) if (case, n) != ("guarded", 32) for arm in check.ARMS}
        for folder in dirs:
            check.require({f.name for f in folder.glob("*.dxil")} == expected, folder)
        for file in sorted(expected):
            label = policy, file
            case, count, arm = file.removesuffix(".dxil").split("-")
            modules, bodies = zip(*(body(folder / file) for folder in dirs))
            compact, fused, alt, fallback = modules
            if case in ("guarded", "short"):
                check.require(len(set(modules)) == 1, (label, "refusal changed"))
                refused += 1
                continue
            changed_or(bodies[0], bodies[2])
            check.require(alt == fallback, (label, "nonmatching suffix changed DXIL"))
            if arm == "before":
                check.require(compact == fused, (label, "unmodified baseline changed"))
                continue
            check.require(compact != fused, (label, "ordinary suffix did not fuse"))
            check.require(any("@dx.op.tertiary.i32(i32 52," in line for line in bodies[1]),
                          (label, "missing fused extract"))
            check.require(not any("@dx.op.tertiary.i32" in line for line in bodies[3]),
                          (label, "unexpected fallback intrinsic"))
            for d, data in zip(dirs, modules):
                baseline = (d / f"{case}-{count}-before.dxil").read_bytes()
                check.require(data != baseline, (label, "silent bypass"))
            records.append(dict(policy=policy, file=file,
                                instructions=list(map(len, bodies)),
                                sha256=[hashlib.sha256(data).hexdigest() for data in modules]))
    check.require(len(records) == 24 and refused == 30, "incomplete fixtures")
    report = dict(accepted=len(records), refused_files=refused, unique_validated=len(checked),
                  order=["compact", "lanes", "reversed-compact", "reversed-lanes"], rows=records)
    (out / "fallback.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"{len(records)} accepted arms fused only in the ordinary lanes case, "
          f"{refused} refusal files stable, {len(checked)} distinct DXIL modules validated")


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path)
    args = cli.parse_args()
    out = args.out.resolve()
    env = prepare(out)
    emit(out, env)
    verify(out)


if __name__ == "__main__":
    main()
