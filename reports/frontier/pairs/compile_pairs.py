"""Generate and validate the two linked material variants on Linux."""
from pathlib import Path
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
CASES = {"full": ("ms", []), "lean": ("ms", ["-DLEAN=1"]),
         "wrong": ("ms", ["-DWRONG=1"]), "color": ("ps", []),
         "water": ("ps", ["-DWATER=1"])}


def build(dest):
    for name, (stage, defines) in CASES.items():
        src = HERE / ("mesh.hlsl" if stage == "ms" else "pixel.hlsl")
        args = ["dxc", "-O3", "-T", stage + "_6_6", "-E", "main", *defines, src]
        sp.run([*args, "-Fo", name + ".dxil", "-Fc", name + ".asm"], cwd=dest, check=True)
        sp.run(["dxv", name + ".dxil"], cwd=dest, check=True)
        sp.run([*args, "-spirv", "-fspv-target-env=vulkan1.3", "-Fo", name + ".spv"],
               cwd=dest, check=True)
        sp.run(["spirv-val", "--target-env", "vulkan1.3", name + ".spv"], cwd=dest, check=True)


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(exist_ok=True)
    build(out)
