"""Check the commuted-OR fallback and an ordinary shader with the same integer folds.

Run from the checkout root with python3 -B reports/native_keys/fallback.py FRESH_EXTERNAL_DIR.
Use the same offline toolchain as reports/native_keys/run.py. This test patches
only scratch copies of the test hook and fixture. It requires no hardware or private data.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess as sp

import check
import run

UNCHANGED = ("reversed-ordinary", "no-lanes-ordinary", "no-fold-ordinary")
# Run these existing settings again with sharing requested. Only the
# full matched sort may produce a different shader.
SHARE = {"share": "fold", "reversed-share": "reversed-fold",
         "no-lanes-share": "no-lanes", "no-fold-share": "lanes",
         "share-ordinary": "ordinary", "reversed-share-ordinary": "reversed-ordinary",
         "no-lanes-share-ordinary": "no-lanes-ordinary", "no-fold-share-ordinary": "no-fold-ordinary"}
CASES = ("compact", "lanes", "reversed-compact", "reversed-lanes",
         "fold", "reversed-fold", "no-lanes", "ordinary") + UNCHANGED + tuple(SHARE)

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
    run.attach(path, "43446832bd0a5499ac59622e255e670363627c104e870e5a928827d07c69b0db",
               b"pub(crate) fn apply(s: &mut Shader) {", COMMUTE)
    anchor = b"    let fused = word.is_some();"
    data = path.read_bytes()
    check.require(data.count(anchor) == 1, "recheck fusion witness")
    path.write_bytes(data.replace(anchor, anchor + WITNESS))
    # These ordinary cases pass inspect() but cannot take the fold. Require
    # byte equality in the Rust fixture as well as in the binary comparison.
    run.attach(path.with_name("fixture.rs"),
               "d14a5ee3fb534c0a9bbc8754c8851a6f42c6ec589eca41a958ecf7632ede84c5",
               b"                if result.is_err()",
               b' || std::env::var_os("JAXE_TEST_EXPECT_UNCHANGED").is_some()')
    return env


def emit(out, env):
    for policy in (0, 1):
        for tag in CASES:
            dest = out / f"{tag}-{policy}"
            dest.mkdir()
            flags = dict(JAXE_TEST_COMPACT_KEY="1", JAXE_TEST_EARLY_KEY="1",
                         JAXE_MESH_EDGE_FLAGS=str(policy), JAXE_TEST_MESH_KEY_DIR=str(dest))
            case = SHARE.get(tag, tag)
            if tag in SHARE:
                flags["JAXE_TEST_SHARE_KEY"] = "1"
            if case.startswith("reversed-"):
                flags["JAXE_TEST_COMMUTE_GUARD"] = "1"
            if case in ("lanes", "reversed-lanes", "fold", "reversed-fold",
                        "ordinary", "reversed-ordinary", "no-fold-ordinary"):
                flags["JAXE_TEST_LANES_KEY"] = "1"
            if case in ("fold", "reversed-fold", "no-lanes", "ordinary",
                        "reversed-ordinary", "no-lanes-ordinary"):
                flags["JAXE_TEST_FOLD_KEY"] = "1"
            if case.endswith("ordinary"):
                flags["JAXE_TEST_FOLD_BASE"] = "1"
            if case in UNCHANGED:
                flags["JAXE_TEST_EXPECT_UNCHANGED"] = "1"
            run.test(out, env, "fixture::native_mesh_keys", **flags)


def changed_or(original, modified):
    """Compare disassembled entry bodies only. Exactly one swapped OR."""
    check.require(len(original) == len(modified), "changed entry length")
    changed = [(a, b) for a, b in zip(original, modified) if a != b]
    check.require(len(changed) == 1, "expected exactly one changed entry instruction")
    old, new = changed[0]
    match = re.fullmatch(r"(%\d+ = or i1 )(%\d+), (%\d+)", old)
    check.require(match and new == match[1] + match[3] + ", " + match[2], "wrong IR variation")


def ordinary_geometry(original, folded, policy, case, n):
    """No sorting and no LDS. Check every emitted position, clear and ordered triple."""
    check.require('@lds' not in folded and 'call i32 @dx.op.unaryBits.i32(' not in folded
                  and 'i32 1049601,' in folded, 'missing ordinary integer fold')
    before = check.decode(original, n, False)
    after = check.decode(folded, n, False, guard_policy=policy)
    words = check.roots(n)
    if case == "plain":
        words.extend(check.guard_words(n))
    positions = check.vertices(n, case == "tie")
    for word in words:
        expected, _, _ = check.reference(n, word, policy, positions)
        source = before(word)
        check.require(source[:2] == (positions, [[check.ZERO]*n, expected]) and after(word) == source,
                      (policy, case, n, hex(word), "ordinary output changed"))
    return len(words)


def verify(out):
    checked = {}
    records = []
    refused = 0
    groups = 0

    def body(path):
        data = path.read_bytes()
        if data not in checked:
            sp.run(["dxv", path], check=True, stdout=sp.DEVNULL)
            dump = sp.check_output(["dxc", "-dumpbin", path], text=True)
            check.require(path.read_bytes() == data, "validator modified input")
            entry = dump.split("define void @main() {")[1].split("\n}")[0]
            checked[data] = (dump, [line.strip() for line in entry.splitlines() if line.strip()])
        return data, checked[data][1]

    for policy in (0, 1):
        dirs = [out / f"{case}-{policy}" for case in CASES]
        expected = {f"{case}-{n}-{arm}.dxil" for case in ("plain", "tie", "short", "guarded")
                    for n in (32, 64, 128) if (case, n) != ("guarded", 32) for arm in check.ARMS}
        for folder in dirs:
            check.require({f.name for f in folder.glob("*.dxil")} == expected, folder)
        for file in sorted(expected):
            label = policy, file
            case, count, arm = file.removesuffix(".dxil").split("-")
            modules, bodies = zip(*(body(folder / file) for folder in dirs))
            compact, fused, alt, fallback, fold, alt_fold, no_lanes, ordinary = modules[:8]
            if case in ("guarded", "short"):
                check.require(len(set(modules)) == 1, (label, "refusal changed"))
                refused += 1
                continue
            changed_or(bodies[0], bodies[2])
            by_case = dict(zip(CASES, modules))
            for tag, original in SHARE.items():
                changed = tag == "share" and arm != "before"
                check.require((by_case[tag] != by_case[original]) == changed,
                              (label, tag, "unexpected sharing decision"))
            check.require(alt == fallback == alt_fold, (label, "nonmatching suffix changed DXIL"))
            check.require(compact == no_lanes, (label, "fold active without lanes"))
            if arm == "before":
                check.require(compact == fused == fold == ordinary, (label, "unmodified baseline changed"))
                check.require(modules[8:11] == (alt, compact, compact), (label, "wrong ordinary baseline"))
                continue
            check.require(len({compact, fused, fold, ordinary, by_case["share"]}) == 5,
                          (label, "missing variant"))
            check.require(any("@dx.op.tertiary.i32(i32 52," in line for line in bodies[1]),
                          (label, "missing fused extract"))
            check.require(not any("@dx.op.tertiary.i32" in line for line in bodies[3]),
                          (label, "unexpected fallback intrinsic"))
            for tag, d, data in zip(CASES, dirs, modules):
                baseline = (d / f"{case}-{count}-before.dxil").read_bytes()
                unchanged = SHARE.get(tag, tag) in UNCHANGED
                check.require((data == baseline) == unchanged, (label, tag, "unexpected change"))
            if arm == "lt":
                # Both direction requests produce exactly the same ordinary shader.
                root = out / f"ordinary-{policy}" / f"{case}-{count}"
                check.require(ordinary == Path(f"{root}-gt.dxil").read_bytes(),
                              (label, "ordinary shader depends on direction"))
                source, _ = body(Path(f"{root}-before.dxil"))
                groups += ordinary_geometry(checked[source][0], checked[ordinary][0], policy, case, int(count))
            records.append(dict(policy=policy, file=file,
                                instructions=list(map(len, bodies)),
                                sha256=[hashlib.sha256(data).hexdigest() for data in modules]))
    check.require(len(records) == 24 and refused == 30, "incomplete fixtures")
    unchanged = sum(SHARE.get(tag, tag) in UNCHANGED for tag in CASES)
    report = dict(accepted=len(records), refused_files=refused, unique_validated=len(checked),
                  order=CASES, ordinary_groups=groups, ordinary_unchanged=unchanged*len(records),
                  rows=records)
    (out / "fallback.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"{len(records)} accepted arms retained compact on commuted guards, "
          f"{refused} refusal files stable, {len(checked)} distinct DXIL modules validated, "
          f"{groups} ordinary groups matched, {report['ordinary_unchanged']} ordinary controls unchanged")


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
