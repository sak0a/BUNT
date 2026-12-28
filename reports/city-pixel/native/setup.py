"""Apply the #69 diagnostic to one dedicated disposable source tree."""
from pathlib import Path
import hashlib
import shutil
import subprocess as sp
import sys
import tempfile

HERE=Path(__file__).resolve().parent
SRC=Path("crates/jaxe-gpu/src")
WRITERS=Path("reports/heap-ownership/writers")
EXTRA={"city69.rs":"city69.rs","binding.rs":"binding.rs","slot.rs":"descriptor/slot.rs","selection.rs":"pipeline/selection.rs"}
PINS = """987a15c6ba04a66f56ec6d1b96b92901f3b6fa935ce8b541d3e738a65cecf3c8  crates/jaxe-gpu/Cargo.toml
df5907f1764ab771af79a34a455ad232505d214bc6cae9bf10306fab18703be3  crates/jaxe-gpu/build.rs
148b5a0e8617c6f87dff6661f7e73d8a294733c19eee30d6b288bce42a15fa44  crates/jaxe-gpu/src/lib.rs
3ac234a888046ea17c4c4b14c5fcf6b53b007ecf02e92da8ddfd090a44d832eb  crates/jaxe-gpu/src/draw.rs
766b0e63099b7ff73c54b06a86751f142dea6b3ac02cab85c4b450d80c696fff  crates/jaxe-gpu/src/host.rs
4a8971f1bfb7bf5e54e7d0e9584680b1485e892ec360edfd0485cd924aa84691  crates/jaxe-gpu/src/pipeline/host.rs
61f2ab8f58d8a63a9277c477f28c4dec9cfc36cd110cf093881f182802d168b9  crates/jaxe-gpu/src/descriptor.rs
7e41724ce4206ca506fee7ce614f55c5f661701e7808e8e8e2484ed370999b4a  crates/jaxe-gpu/src/descriptor/host.rs
2cedc868cc838f22c4975ffe3ad212cf8b6871cb49d7f8899cfd555f12c80c58  crates/jaxe-gpu/src/byteviews.rs
f4705345369c403ac92c4f65f28adbe7fe93952b3db53b915b8dc73963935b50  reports/heap-ownership/writers/capture.rs
6555f1b4c5e706df5f7a8a942e15a515b7b447a92c17ee2a19a6acd014708c2b  reports/heap-ownership/writers/host.patch"""

def patch(source, work):
    for line in PINS.splitlines():
        sha,name=line.split()
        data=(source/name).read_bytes().replace(b"\r\n",b"\n")
        if hashlib.sha256(data).hexdigest()!=sha:
            raise ValueError(f"unreviewed input {name}")
        (work/name).parent.mkdir(parents=True,exist_ok=True)
        (work/name).write_bytes(data)
    for name in ["host.patch", "screen.patch"]:
        p=work/WRITERS/name if name=="host.patch" else HERE/name
        # Apply to a detached copy. Outside the source repository even if run in its parent.
        sp.run(["git","apply","--whitespace=error","-"],input=p.read_bytes().replace(b"\r\n",b"\n"),check=True,cwd=work)
        if name=="host.patch":
            shutil.copyfile(work/WRITERS/"capture.rs",work/SRC/"descriptor/capture.rs")
    for name,dst in EXTRA.items():
        shutil.copyfile(HERE/name,work/SRC/dst)


def install(source):
    for file in [*EXTRA.values(),"descriptor/capture.rs"]:
        if (source/SRC/file).exists():
            raise ValueError(f"existing module {file}")
    with tempfile.TemporaryDirectory() as temp:
        work=Path(temp).resolve()
        patch(source, work)
        for file in (work/SRC.parent).rglob("*"):
            if file.is_file() and file.name!="build.rs":
                shutil.copyfile(file, source/file.relative_to(work))
    print("Applied city-screen to disposable GPU sources. Route hook required separately.")


if __name__=="__main__":
    if len(sys.argv)!=2:
        raise SystemExit("usage: python -B setup.py DISPOSABLE_SOURCE_ROOT")
    install(Path(sys.argv[1]).resolve())
