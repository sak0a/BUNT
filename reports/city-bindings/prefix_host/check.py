"""Verify the V2 corpus, then test a short-buffer adapter in private scratch."""
import argparse
import csv
from hashlib import sha256
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess as sp
import tempfile

HERE = Path(__file__).resolve().parent
ABI = b"BUNT_PIXEL_METADATA_V2 t1 space8 R32G32_UINT 1024 stride shift\n"
NAMES = {f"w{w}-{kind}-{n}.dxil" for w in (32, 64)
         for kind in ("plain", "masked") for n in range(4)}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def pinned(path):
    with path.open(newline="") as f:
        rows = list(csv.DictReader(f))
    require(len(rows) == len(NAMES) and {r["file"] for r in rows} == NAMES, path.name)
    return {r["file"]: r["request_sha256"] for r in rows if r["admitted"] == "1"}


def narrow(path):
    # Match the actual operand of the only typed load. Seeing a 1023
    # literal elsewhere in the shader does not establish this bound.
    dump = sp.check_output(["dxc", "-dumpbin", path], text=True)
    loads = re.findall(r"@dx\.op\.bufferLoad\.i32\(i32 68, %dx\.types\.Handle %\d+, i32 (%\d+), i32 undef\)", dump)
    return (len(loads) == 1 and dump.count(" ; BufferLoad(") == 1
            and all(t in dump for t in ("TypedBuffer<2xU32>", "t1,space8", "t255,space1", "t253,space1"))
            and len(re.findall(rf"^ *{loads[0]} = and i32 %\d+, 1023 *$", dump, re.M)) == 1)


def allowed(pins, name, data, manifest):
    return manifest == ABI and sha256(data).hexdigest() == pins.get(name)


def corpus(tree, output, work):
    admitted = []
    for profile, count in (("generic", 4), ("amd", 8), ("rdna2", 0)):
        sub = output if profile == "generic" else output / profile
        files = sub / "paired"
        csv_name = "results.csv" if profile == "generic" else f"{profile}-results.csv"
        v1 = pinned(tree / "reports/city-bindings/pixel_emit" / csv_name)
        pins = pinned(HERE.parent / "prefix_emit" / csv_name)
        require(pins == {n: d for n, d in v1.items() if n.endswith(("-0.dxil", "-1.dxil"))}
                and len(pins) == count, f"{profile} admission drift")
        checks = (files / "SHA256SUMS").read_text().splitlines()
        require(len(checks) == len(NAMES), "wrong checksum count")
        require({p.name for p in files.glob("*.dxil")} == NAMES, "unexpected DXIL files")
        require({p.stem for p in files.glob("*.abi")} == {Path(n).stem for n in pins},
                f"{profile} wrong manifest set")
        for name in sorted(NAMES):
            path = files / name
            data = path.read_bytes()
            digest = sha256(data).hexdigest()
            require(checks.count(f"{digest}  {name}") == 1, "bad DXIL checksum")
            if name not in pins:
                require(not allowed(pins, name, data, ABI), "unadmitted shader accepted")
                continue
            manifest = path.with_suffix(".abi").read_bytes()
            require(allowed(pins, name, data, manifest), f"{profile} unpinned {name}")
            require(not allowed(pins, name, data, ABI[:-1]), "bad ABI accepted")
            require(not allowed(pins, name, data[:-1], manifest), "stale DXIL accepted")
            # Disassemble the same immutable copy later embedded in Rust.
            target = work / f"{profile}-{name}"
            target.write_bytes(data)
            require(narrow(target), "unproven typed slot")
            admitted.append((profile, name, data, manifest))
        if count:
            # A real V1 shader with the same ABI shape but a wider mask.
            wide = (files / "w32-plain-2.v1").read_bytes()
            require(sha256(wide).hexdigest() == v1["w32-plain-2.dxil"], "wrong wide control")
            require(not allowed(pins, "w32-plain-0.dxil", wide, ABI), "renamed wide shader")
            (work / "wide.dxil").write_bytes(wide)
            require(not narrow(work / "wide.dxil"), "accepted 21-bit address")
        print(f"PASS {profile} pinned {count} of 16, refused {16-count}")
    for profile, name, data, manifest in admitted:
        wrong = "amd-results.csv" if profile == "generic" else "results.csv"
        other = pinned(HERE.parent / "prefix_emit" / wrong)
        require(not allowed(other, name, data, manifest), "accepted wrong profile")
    print("PASS 21-bit V1 controls, renamed, stale and wrong-profile shaders refused")
    return admitted


def run(tree, output, work):
    host = tree / "reports/city-bindings/pixel_host"
    for name in ("adapter.rs", "d3d12.rs", "exercise.rs", "producer.rs", "Cargo.toml"):
        shutil.copyfile(host / name, work / name)
    sp.run(["git", "apply", "--whitespace=error", HERE / "prefix.patch"], cwd=work, check=True)
    runpy.run_path(str(host / "check.py"))["fixture"](tree, work)
    admitted = corpus(tree, output, work)
    for i, (profile, name, data, manifest) in enumerate(admitted):
        (work / "admitted.dxil").write_bytes(data)
        (work / "admitted.abi").write_bytes(manifest)
        sp.run(["rustc", "--cfg", "bunt_fixture", "--edition=2024", "-O", "-Dwarnings",
                "adapter.rs", "-o", "exercise"], cwd=work, check=True)
        out = sp.check_output(["./exercise"], cwd=work, text=True)
        require(out.count("slots 1024 bytes 8192") == 2, "incomplete publication")
        require(all((work / f"epoch{e}.bin").stat().st_size == 8192 for e in (0, 1)),
                "wrong upload byte count")
        if i == 0:
            print(out, end="")
        # Check one native build per admitted profile. Each build embeds
        # one byte-identical approved pixel shader as a positive control.
        if i in (0, 4):
            sp.run(["cargo", "check", "-q", "--offline", "--target", "x86_64-pc-windows-msvc"],
                   cwd=work, env={**os.environ, "CARGO_TARGET_DIR": str(work / "target")}, check=True)
            print(f"PASS {profile} MSVC type check for {name}")
    print(f"PASS {len(admitted)} named fixtures, two epochs each. No hardware execution.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("prefix_emit_output", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="bunt-prefix-") as temp:
        run(args.checkout.resolve(), args.prefix_emit_output.resolve(), Path(temp))
