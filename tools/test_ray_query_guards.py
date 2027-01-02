"""Check optimized replacement DXIL for ray input and committed-hit guards."""

import argparse
import re
import subprocess
from pathlib import Path


# Keep the two already guarded WithFar shaders as positive controls.
PROGRAMS = (
    "306e8053bb5c7b83", "3592426e3e9142d8", "36f04a4ed0ad1d9b",
    "3adb6fc86da11a5b", "3d121c93c7f9a057", "9ac4b1d124bf5473",
    "a1b20bc47e3c9597", "a74a0746279f960d", "aeb93e0888250bd3",
    "b58eb3ca6ee46427", "be59cd593738e557", "f22a76fcb967ee59",
)
QUERY = re.compile(
    r"@dx\.op\.rayQuery_State\w+\.\w+\(i32 \d+, i32 (%\d+).*?; RayQuery_Committed(\w+)\("
)
BINNING = "6d7fe7745ab9c6d8.compute.dxil"
PROBE = "f22a76fcb967ee59.compute.dxil"
# The tight texts of the ray programs, and the guards each is built with.
TIGHT = {
    BINNING: ("ray-binning-guard", "ray-limit", "ray-binning-limit"),
    PROBE: ("probe-finite", "probe-limit", "probe-finite-limit"),
}
TIGHT_TEXTS = Path(__file__).resolve().parents[1] / "shaders/replace/tight"


def check_binning(assembly, guarded):
    """Check the inputs DXC actually passes to each inline query in this shader."""
    traces = list(re.finditer(r"call void @dx\.op\.rayQuery_TraceRayInline\((.*?)\)", assembly))
    if (len(traces) != 7
            or assembly.count("RayQuery_Abort(") != 7
            or assembly.count("RayQuery_CommittedStatus(") != 7):
        raise ValueError("expected seven bounded ray queries with status checks")
    check_kind = "IsFinite" if guarded else "IsNaN"
    start = 0
    for site, trace in enumerate(traces, 1):
        # TMin is literal zero. TMax can be a constant or a register.
        components = re.findall(r"float (%\d+)", trace[1])[:6]
        before = assembly[start:trace.start()]
        checked = re.findall(r"float (%\d+)\)\s*; " + check_kind + r"\(", before)
        if len(components) != 6 or sorted(checked) != sorted(components):
            raise ValueError(f"ray {site} missing {check_kind} on origin or direction")
        if guarded:
            compared = re.findall(r"fcmp (?:fast )?une float (%\d+), 0\.000000e\+00", before)
            if not set(components[3:]).issubset(compared):
                raise ValueError(f"ray {site} missing zero-direction check")
        start = trace.end()


def check_tight_probe(assembly, guarded):
    """Check the five probe rays of the tight text, which asks several numbers at once.

    The build follows each number of each ray (apps/bunt-engine/ray_guards.rs). Here the
    questions in front of each ray are counted, in both of DXC's spellings. One is
    for the place, where the last two rays start. The guard adds one for each of
    the other three.
    """
    parts = re.split(r"call void @dx\.op\.rayQuery_TraceRayInline\(", assembly)
    if len(parts) != 6 or assembly.count("RayQuery_Abort(") != 5:
        raise ValueError("expected five bounded ray queries")
    for site, (before, least) in enumerate(zip(parts, (2, 1, 1) if guarded else (1,)), 1):
        asked = re.findall(r"icmp (?:ult i32 %\d+, 2139095040|ugt i32 %\d+, 2139095039)\b", before)
        if len(asked) < least:
            raise ValueError(f"probe ray {site} missing a question for finite numbers")


def tight_files(folder, texts=TIGHT_TEXTS):
    """The compiled tight ray programs, each form. None where the tree has no text for them."""
    files = []
    for name, guards in TIGHT.items():
        if not (texts / name.replace(".dxil", ".hlsl")).is_file():
            continue
        for guard in ("", *guards):
            found = sorted(folder.glob("tight/*/" + (f"{guard}/*/" if guard else "") + name))
            if not found:
                raise SystemExit(f"missing tight/{guard or 'plain'} {name}")
            files.extend(path.relative_to(folder).as_posix() for path in found)
    return files


def check(assembly):
    """Count attribute reads sharing a block with the same query's status.

    CommittedRayT can supply the ray's extent on a miss. Only the triangle
    and instance record fields need the triangle branch in these programs.
    This checks the observed compiler failure, not arbitrary control flow.
    """
    attributes = statuses = unsafe = 0
    for block in re.split(r"^; <label>:\d+\b[^\n]*", assembly, flags=re.MULTILINE):
        ops = QUERY.findall(block)
        checked = {handle for handle, field in ops if field == "Status"}
        statuses += len(checked)
        for handle, field in ops:
            if field.startswith(("Instance", "Geometry", "Primitive", "Triangle")):
                attributes += 1
                unsafe += handle in checked
    if not statuses or not attributes:
        raise ValueError("no query status or attribute calls found in DXC output")
    return attributes, unsafe


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="built shader-replace folder")
    parser.add_argument("--dxc", default="dxc")
    args = parser.parse_args()
    files = [f"{key}.compute.dxil" for key in PROGRAMS]
    files.extend(f"gather-verify/{key}.compute.dxil" for key in ("3592426e3e9142d8", "b58eb3ca6ee46427"))
    files.append("radeon-lighting/f22a76fcb967ee59.compute.dxil")
    files.append(BINNING)
    variants = sorted(args.folder.glob(f"ray-binning-guard/*/{BINNING}"))
    if not variants:
        raise SystemExit("missing guarded ray binning shader")
    files.extend(path.relative_to(args.folder).as_posix() for path in variants)
    for folder in ("ray-binning-limit", "ray-limit", "probe-finite", "probe-limit", "probe-finite-limit"):
        packs = ("", "radeon-lighting") if folder.startswith("probe-") else ("",)
        for pack in packs:
            root = args.folder / pack / folder
            found = sorted(root.glob("*/" + (PROBE if pack or folder.startswith("probe-") else BINNING)))
            if not found:
                raise SystemExit(f"missing {pack}/{folder} replacement")
            files.extend(path.relative_to(args.folder).as_posix() for path in found)
    files.extend(tight_files(args.folder))
    failures = []
    for name in files:
        asm = subprocess.check_output([args.dxc, "-dumpbin", args.folder / name], text=True)
        folder = name.split("/")[-3] if name.count("/") >= 2 else ""
        if name.endswith(BINNING):
            check_binning(asm, guarded=folder.startswith("ray-binning-"))
        if folder.endswith("-limit") and not re.search(r"i32 4095\)\s*; UMin\(", asm):
            raise ValueError(f"{name} missing the candidate cap")
        if name.startswith("tight/") and name.endswith(PROBE):
            check_tight_probe(asm, guarded=folder.startswith("probe-finite"))
        elif folder.startswith("probe-finite"):
            if len(re.findall(r"icmp ult i32 %\d+, 2139095040", asm)) < 30:
                raise ValueError(f"{name} missing finite guards on the five probe rays")
        total, bad = check(asm)
        print(f"{name}  {bad} of {total} reads in the status block")
        if bad:
            failures.append(name)
    if failures:
        raise SystemExit(f"{len(failures)} shaders read attributes in the status block")


if __name__ == "__main__":
    main()
