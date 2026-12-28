"""Independent bounds check and a direct-only Vulkan descriptor layout."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess as sp

HERE = Path(__file__).resolve().parent
ABI = b"BUNT_PRIVATE_DRAW_PIXEL_OFFSET_V1 b0[0] byte_offset_or_skip\n"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(tree, pixel, tools, lvp, out):
    require(not out.is_relative_to(tree), "use new scratch outside the checkout")
    out.mkdir(parents=True)
    os.chdir(out)
    # Share the tested host code rather than copying the calculation.
    src = (HERE.parent / "draw.inc").read_text()
    require(src.count("    auto pack=") == 1, "expected exactly one pack lambda")
    start = src.index("    auto pack=")
    end = src.index("\n    };", start) + len("\n    };")
    Path("pack.inc").write_text(src[start:end] + "\n")
    shutil.copyfile(HERE / "bounds.cpp", "bounds.cpp")
    sp.run(["g++", "-std=c++17", "-O2", "-fsanitize=undefined",
            "-fno-sanitize-recover=all", "bounds.cpp", "-o", "bounds"], check=True)
    sp.run(["./bounds"], check=True, timeout=90)
    quad = tree / "reports/city-work/pixel"
    base = tree / "reports/city-bindings/drivers"
    target = Path("raster.cpp")
    shutil.copyfile(quad / target.name, target)
    sp.run(["git", "apply", "--whitespace=error", base / "raster.patch"], check=True)
    require(sha(target) == "ad2da0c94d3b006549ed7663431ad2c27281c3f01a4b72950b8e9bef7958a02f",
            "recheck baseline driver")
    sp.run(["git", "apply", "--whitespace=error", HERE / "direct.patch"], check=True)
    sp.run(["g++", "-std=c++17", "-O2", target, "-l:libvulkan.so.1", "-o", "only"], check=True)
    sp.run(["dxc", "-spirv", "-T", "vs_6_6", "-E", "vert", "-fspv-target-env=vulkan1.3",
            quad / "quad.hlsl", "-Fo", "vert.spv"], check=True)
    sp.run(["spirv-val", "--target-env", "vulkan1.3", "vert.spv"], check=True)
    with (HERE.parent / "pins.csv").open(newline="") as stream:
        rows = list(csv.reader(stream))
    require(len(rows) == 2 and {name for name, _ in rows} ==
            {"w64-plain-0.dxil", "w64-masked-0.dxil"}, "unexpected cases")
    env = dict(os.environ, VK_DRIVER_FILES=str(lvp), VK_ICD_FILENAMES=str(lvp))
    for name, pin in rows:
        path = pixel / "direct" / name
        require(sha(path) == pin and path.with_suffix(".abi").read_bytes() == ABI, name)
        sp.run(["dxv", path], stdout=sp.DEVNULL, check=True)
        sp.run([tools / "convert", path, "ps0.spv", "ssbo"], check=True)
        sp.run(["spirv-val", "--target-env", "vulkan1.3", "ps0.spv"], check=True)
        asm = sp.check_output(["spirv-dis", "ps0.spv"], text=True)
        # Translation preserves two dead declarations. Fail before submitting
        # unless all executable references exclude those descriptor variables.
        declarations = re.findall(r"OpDecorate (%\w+) Binding (\d+)$", asm, re.M)
        require(sorted(b for _, b in declarations) == ["0", "2", "4", "6"], "unexpected bindings")
        used = set(re.findall(r"%\w+", asm.split(" = OpFunction ", 1)[1]))
        require({b for var, b in declarations if var in used} == {"0", "2"}, "unsafe lookup")
        # Run unchanged output first. Then confirm that removing the unused
        # interface really leaves only the root packet and payload variables.
        for variant in ("original-spv", "trimmed-spv"):
            if variant == "trimmed-spv":
                Path("ps0.spv").replace("untrimmed.spv")
                sp.run(["spirv-opt", "--target-env=vulkan1.3", "--remove-unused-interface-variables",
                        "--eliminate-dead-variables", "untrimmed.spv", "-o", "ps0.spv"], check=True)
                sp.run(["spirv-val", "--target-env", "vulkan1.3", "ps0.spv"], check=True)
                trim = sp.check_output(["spirv-dis", "ps0.spv"], text=True)
                require(sorted(re.findall(r"\bBinding (\d+)", trim)) == ["0", "2"], "extra bindings")
            draw = sp.run(["./only", str(int("masked" in name)), "1", "1"],
                          capture_output=True, text=True, env=env, timeout=90)
            lines = draw.stdout.splitlines()
            require(draw.returncode == 0 and not draw.stderr and len(lines) == 2
                    and "llvmpipe" in lines[0] and
                    lines[1] == "No metadata descriptors, 1024 pairs, 17 stale roots, 0 errors",
                    (name, draw.returncode, draw.stderr[:400], draw.stdout[:400]))
            print(name, variant, *lines, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("checkout", "amd", "pixel_tools", "lvp_icd", "new_directory"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    run(args.checkout.resolve(), args.amd.resolve(), args.pixel_tools.resolve(),
        args.lvp_icd.resolve(), args.new_directory.resolve())
