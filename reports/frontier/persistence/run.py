"""Build an isolated Linux Rust harness from the checked-out BUNT sources."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
GPU = ROOT / "crates/jaxe-gpu/src"


def read(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"review extraction for changed source {path.name}")
    return data.decode()


def span(text, start, end):
    a = text.index(start)
    return text[a:text.index(end, a + len(start))]


def extract(src):
    cache = read(GPU / "shader_cache.rs", "e31a25153f46e3cd2b9b275f3db9d9eaa5e579f426bbadbb7fbd3b8c0f3dff4f")
    pack = read(GPU / "shader_cache/packed.rs", "a0bcbf5def3a060e8796f3a52fef3b5d11188e358c4908a300efaecd2fd95600")
    gate = read(GPU / "pipeline/compile.rs", "5a99c86185b1a0ebf9f0b88420dd21d1e4cb2efb1b0ef819d721351931181d4f")
    read(ROOT / "crates/jaxe-pipeline/src/cache.rs", "f957dcc85641227fdd2b238b3929de4ca69f553422f3ca6ebabcfbce5a8aa413")
    # Identical baseline and candidate converter, authentication and decoding.
    baseline = span(cache, "fn cached(", "#[test]")
    deferred = baseline.replace("fn cached(", "fn deferred(ledger: &Ledger,")
    deferred = deferred.replace("packed::remember(key.bytes(), &bytes);", "ledger.send(key, bytes, false);", 1)
    save = span(deferred, "if let Err(error) = cache.store", "let counter =")
    assert save.count("packed::remember(") == 1
    deferred = deferred.replace(save, "ledger.send(key, bytes, true);\n    ")
    shader = (
        span(cache, "use std::sync::OnceLock;", "mod packed;")
        + span(cache, "static PACK:", "pub fn audit_result")
        + span(cache, "static CACHE:", "/// Keeps translated")
        + span(cache, "struct Translate<F>", "fn cached(")
        + baseline + deferred + cache[cache.index("fn seal("):]
    )
    (src / "cache.rs").write_text(shader)
    # Windows file creation and mapping are outside the fixture. Keep the real
    # append logic with a test notification just before locking the writer.
    append = span(pack, "pub(super) fn remember", "pub(super) struct Pack")
    append = append.replace("let Ok(mut guard)", "super::before_lock();\n    let Ok(mut guard)")
    portable = (
        span(pack, "const HEADER:", "pub(super) fn start") + append
        + "impl Pack {\n" + span(pack, "    fn index(", "/// Close the optional")
        + span(pack, "fn close_writer()", "/// Compact complete")
    )
    (src / "pack.rs").write_text(portable)
    (src / "gate.rs").write_text(span(gate, "use std::sync::", "static DRIVER:"))


def run(work):
    folder = Path(tempfile.mkdtemp(prefix="probe-", dir=work))
    print("Isolated crate", folder, flush=True)
    src = folder / "src"
    src.mkdir()
    extract(src)
    for name in ("ledger.rs", "lib.rs", "packed.rs"):
        shutil.copyfile(HERE / name, src / name)
    manifest = '''[package]
name = "jaxe-persistence-probe"
version = "0.0.0"
edition = "2024"
publish = false
[profile.test]
debug = 0
[workspace]
[dependencies]
anyhow = "1"
blake3 = "1"
tracing = "0.1"
'''
    for dep in ("jaxe-pipeline", "jaxe-shader", "jaxe-tracy"):
        path = json.dumps(str(ROOT / "crates" / dep))
        manifest += f"{dep} = {{ path = {path} }}\n"
    (folder / "Cargo.toml").write_text(manifest)
    shutil.copyfile(ROOT / "Cargo.lock", folder / "Cargo.lock")
    tests = ["cargo", "+1.98.1", "test", "--offline", "-j", "3", "--lib", "--target-dir", str(work / "target")]
    # Run the binary directly after building. Killing cargo alone could leave
    # its test child alive with the fixture writer locked.
    build = subprocess.run(tests + ["--no-run", "--message-format=json-render-diagnostics"],
                           cwd=folder, check=True, stdout=subprocess.PIPE, text=True)
    events = map(json.loads, build.stdout.splitlines())
    executable, = [e["executable"] for e in events
                   if e["reason"] == "compiler-artifact" and e["profile"]["test"]
                   and e.get("executable")]
    result = subprocess.run([executable, "--nocapture", "--test-threads=1"],
                            cwd=folder, timeout=30, check=True, text=True, stdout=subprocess.PIPE)
    print(result.stdout, end="")
    if "test result: ok. 1 passed; 0 failed; 0 ignored;" not in result.stdout:
        raise RuntimeError("expected one passing persistence test")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scratch", type=Path)
    work = parser.parse_args().scratch.resolve()
    if work.is_relative_to(ROOT) or any((p / ".jaxe-root").exists() for p in (work, *work.parents)):
        parser.error("choose a dedicated scratch directory outside the checkout")
    work.mkdir(parents=True, exist_ok=True)
    run(work)
