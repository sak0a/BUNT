"""Reproduce the CPU writer, publication, typed Vulkan and Windows build checks."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile

HERE = Path(__file__).resolve().parent
ABI = b"BUNT_PIXEL_METADATA_V1 t1 space8 R32G32_UINT 2097152 stride shift\n"


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def check_source(path, expected):
    src = path.read_text()
    require(hashlib.sha256(src.encode()).hexdigest() == expected, f"source changed: {path.name}")
    return src


def fixture(root, work):
    host = check_source(root / "crates/jaxe-gpu/src/descriptor/host.rs",
                        "7e41724ce4206ca506fee7ce614f55c5f661701e7808e8e8e2484ed370999b4a")
    shader = check_source(root / "crates/jaxe-shader/src/emit/shader.rs",
                          "1e3d2a676fd20e5e9126f4b44ffc493987e4c67de3348e914de5e253f22a1876")
    source = ['include!("producer.rs");']
    for name in ("SLOT_STRIDES", "SLOT_STRIDES_COUNT", "SLOT_STRIDE_CBV", "SLOT_SHIFTS"):
        start = shader.index(f"pub const {name}:")
        source.append(shader[start:shader.index(";", start)+1])
    start = host.index("pub(crate) const SHIFT_STRUCTURE:")
    source.append(host[start:host.index(";", start)+1])
    for name in ("fn raw_window(", "pub(crate) struct Shifts {", "impl Shifts {",
                 "pub(super) fn write_shift("):
        start = host.index(name)
        source.append(host[start:host.index("\n}", start)+2])
    start = host.index("        if let Some((_, _, data)) = &self.strides", host.index("    fn note_buffer("))
    end = host.index("        // The shadow of the membership", start)
    source += ["impl Mirror { fn write(&self,index:u32,stride:Option<u32>,view:Option<&View>){",
               host[start:end], "}}"]
    (work / "real.rs").write_text("\n".join(source).replace("jaxe_shader::emit::", ""))


def vulkan(root, work):
    base = root / "reports/city-work/pixel_reviewer"
    src = check_source(base / "typed.cpp",
                       "4bf0b4a3bfab8f154263cfee11e8779da29d204e62d90b5416d3911d7b6d78d1")
    shader = check_source(base / "typed-test.hlsl",
                          "9079d590607e4ef33e453ba53dc64baa588d3a5bce0df6bac4d4c58b496e20e1")
    runner = check_source(base / "typed.sh",
                          "6376e2660a0be2c7864d577676a163e6e36a82eb71eb651eaa33d879b7e18b93")
    start = src.index("        // Publish a complete snapshot")
    end = src.index("        for(int mode", start)
    # Do not generate or repair the paired values in this consumer.
    src = src[:start] + """
        std::ifstream in_table("epoch"+std::to_string(epoch)+".bin",std::ios::binary);
        in_table.read(reinterpret_cast<char*>(data),2*N*sizeof(uint32_t));
        assert(in_table);
        in_table.read(reinterpret_cast<char*>(data+3*N),2*N*sizeof(uint32_t));
        assert(in_table && in_table.peek()==std::char_traits<char>::eof());
    """ + src[end:]
    (work / "typed.cpp").write_text(src)
    # Force raw indices whose byte offsets would overflow before clamping.
    shader = shader.replace("0xffffffffU : j;", "0xffffffffU : j==N+62 ? 0x20000000U : j==N+61 ? 0x40000000U : j;")
    (work / "typed-test.hlsl").write_text(shader)
    (work / "typed.sh").write_text(runner)
    completed = sp.run(["bash", "typed.sh"], text=True, capture_output=True, cwd=work)
    print(completed.stdout, end="")
    print(completed.stderr, end="")
    completed.check_returncode()
    require(not completed.stderr and "Validation Error" not in completed.stdout,
            "Vulkan diagnostic")
    require(completed.stdout.count("mismatches=0\n") == 6, "incomplete dispatch")


def verify_manifest(path, profile="generic"):
    require(path.read_bytes() == ABI, "invalid manifest bytes")
    dxil = path.with_suffix(".dxil")
    lines = (path.parent / "SHA256SUMS").read_text().splitlines()
    digest = hashlib.sha256(dxil.read_bytes()).hexdigest()
    require(lines.count(f"{digest}  {dxil.name}") == 1, "wrong DXIL fixture")
    # A renamed or stale shader and its own checksum can agree. Check
    # the fixture against the reviewed corpus as well as that sidecar.
    corpus = "amd-results.csv" if profile == "amd" else "results.csv"
    with (HERE.parent / "pixel_emit" / corpus).open(newline="") as stream:
        accepted = [row for row in csv.DictReader(stream)
                    if row["file"] == dxil.name and row["admitted"] == "1"]
    require(len(accepted) == 1 and accepted[0]["request_sha256"] == digest,
            "DXIL does not match the reviewed pixel fixture")
    dump = sp.check_output(["dxc", "-dumpbin", dxil], text=True)
    for token in ("t255,space1", "t253,space1", "t1,space8", "TypedBuffer<2xU32>",
                  "@dx.op.bufferLoad.i32("):
        require(token in dump, f"missing {token}")
    print(f"PASS emitted ABI and DXIL fixture {dxil.name} {digest}")


def run(args, work):
    root = args.checkout.resolve()
    for name in ("adapter.rs", "d3d12.rs", "exercise.rs", "producer.rs", "Cargo.toml"):
        shutil.copyfile(HERE / name, work / name)
    fixture(root, work)
    sp.run(["rustc", "--cfg", "bunt_fixture", "--edition=2024", "-O", "-Dwarnings", "adapter.rs", "-o", "exercise"],
           cwd=work, check=True)
    command = ["./exercise"]
    if args.manifest:
        verify_manifest(args.manifest, args.profile)
        command.append(args.manifest.resolve())
    else:
        print("Standalone ABI literal, pass a pixel_emit .abi file to check a real variant")
    sp.run(command, cwd=work, check=True)
    vulkan(root, work)
    sp.run(["cargo", "check", "-q", "--offline", "--target", "x86_64-pc-windows-msvc"], cwd=work,
           env={**os.environ, "CARGO_TARGET_DIR": str(work / "target")}, check=True)
    print("PASS D3D12 cross-check, native execution untested")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("manifest", type=Path, nargs="?")
    parser.add_argument("--profile", default="generic", choices=("generic", "amd"))
    args = parser.parse_args()
    require(args.profile == "generic" or args.manifest is not None, "AMD profile needs emitted DXIL")
    with tempfile.TemporaryDirectory(prefix="bunt-pixel-") as directory:
        run(args, Path(directory))
