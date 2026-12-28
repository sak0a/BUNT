"""Exercise rejected PS, VS, ABI and root inputs on disposable local fixtures."""
from pathlib import Path
import runpy
import shutil
import sys
import tempfile

HERE = Path(__file__).resolve().parent


def run(repo, prefix, scratch):
    # Reuse the real entry point, including its DXC invocation and pins.
    lease = scratch / "lease"
    shutil.copytree(HERE / "lease", lease)
    prepare = runpy.run_path(str(lease / "check.py"))["prepare"]
    root = lease / "draw.hlsl"
    original = root.read_text()
    fixture = Path("amd/paired/w64-masked-0.dxil")
    private = scratch / "prefix"
    path = private / fixture
    path.parent.mkdir(parents=True)
    suffixes = (".dxil", ".abi")
    for suffix in suffixes:
        shutil.copyfile((prefix / fixture).with_suffix(suffix), path.with_suffix(suffix))

    def reject(name, reason):
        try:
            prepare(repo, private, scratch / name)
        except ValueError as exc:
            if reason not in str(exc):
                raise
            print(f"PASS rejected {name}")
            return
        raise RuntimeError(f"accepted {name}")

    for suffix in suffixes:
        f = path.with_suffix(suffix)
        data = f.read_bytes()
        f.write_bytes(data[:-1] + bytes([data[-1] ^ 1]))
        reject("changed" + suffix, "only the exact reviewed AMD")
        f.write_bytes(data)

    for name, old, new in [
        ("short-b0", "Constants=4", "Constants=3"),
        ("long-b0", "Constants=4", "Constants=5"),
        ("second-entry", "numDescriptors=1", "numDescriptors=2"),
        ("off-end", "numDescriptors=1", "numDescriptors=1,offset=1"),
        ("changed-vs", "0.25", "0.75"),
    ]:
        if original.count(old) != 1:
            raise RuntimeError(f"bad mutation {name}")
        root.write_text(original.replace(old, new))
        expected = "owned.vs" if name == "changed-vs" else "owned.root"
        reject(name, "unreviewed companion " + expected)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="ownership-guards-") as tmp:
        run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), Path(tmp))
