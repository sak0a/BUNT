"""Install in a disposable tree or test the exact installed hooks on Linux."""
from pathlib import Path
import hashlib
import shutil
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
SRC = Path("crates/jaxe-gpu/src")
PINS = """ebd508dd64e2b389e5a9045a749533bd86d526d011859cf3626f776a2e614294  pipeline.rs
b7acb0fe5ab014c8421359b9cb08e7ca0e46f5fb51e991730753f61003edb096  pipeline/make.rs
a3181e663baab5886d10fbe60be1e9ade03bdb79ade12d80cd3dea5077021f32  pipeline/blobs.rs
766b0e63099b7ff73c54b06a86751f142dea6b3ac02cab85c4b450d80c696fff  host.rs
5e94f855be58b2042cf31ed790c4b068afcde8b63335827e29676ef924cf2081  frame_trace.rs"""


def prepare(root, work):
    for line in PINS.splitlines():
        digest, name = line.split()
        data = (root / SRC / name).read_bytes().replace(b"\r\n", b"\n")
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"unreviewed or already patched input {name}")
        out = work / SRC / name
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_bytes(data)
    sp.run(["git", "apply", "--whitespace=error", "-"], cwd=work, check=True,
           input=(HERE / "trace.patch").read_bytes().replace(b"\r\n", b"\n"))
    for line in PINS.splitlines():
        digest, name = line.split()
        if hashlib.sha256((work / SRC / name).read_bytes()).hexdigest() == digest:
            raise ValueError(f"unapplied patch for {name}")
    shutil.copyfile(HERE / "wait_detail.rs", work / SRC / "pipeline/wait_detail.rs")


def check(work):
    src = work / SRC
    make = (src / "pipeline/make.rs").read_text()
    blobs = (src / "pipeline/blobs.rs").read_text()
    trace = (src / "frame_trace.rs").read_text()
    host = (src / "host.rs").read_text()
    for data, token, count in [
        (make, "note_wait(p, started,", 3),
        (make, "self.wait_build.set(Box::new(build))", 1),
        (blobs, "time(Phase::Gate,", 2),
        (blobs, "time(Phase::Cached,", 1),
        (blobs, "time(Phase::Fresh,", 1),
        (host, "gpu, pipeline, spike);", 1),
        (trace, "pipeline: wait.us,", 1),
        (trace, "pipeline_max_us = self.pipeline,", 1),
    ]:
        if data.count(token) != count:
            raise ValueError(f"unexpected instrumentation for {token}")
    # Execute real wait producer and trace writer branch with a fake log sink.
    start = make.index("static LONGEST:")
    end = make.index("/// The host pipeline if it is made", start)
    (work / "producer.rs").write_text(make[start:end])
    start = trace.index("        let w = &self.wait;")
    end = trace.index("        if self.interval >= 100_000", start)
    (work / "writer.rs").write_text("impl Sample { fn emit(&self) {\n" + trace[start:end] + "} }")
    shutil.copyfile(src / "pipeline/wait_detail.rs", work / "wait_detail.rs")
    shutil.copyfile(HERE / "fixture.rs", work / "fixture.rs")
    sp.run(["rustc", "--edition=2024", "--test", "fixture.rs", "-o", "verify"], cwd=work, check=True)
    sp.run([work / "verify"], cwd=work, check=True)


def run(root, install):
    if (root / SRC / "pipeline/wait_detail.rs").exists():
        raise ValueError("existing diagnostic module")
    with tempfile.TemporaryDirectory() as temp:
        work = Path(temp).resolve()
        prepare(root, work)
        if install:
            for file in (work / SRC).rglob("*.rs"):
                shutil.copyfile(file, root / file.relative_to(work))
            print("Wait probe installed. Diagnostic build only.")
        else:
            check(work)


if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] not in ("check", "install"):
        raise SystemExit("usage: verify.py check|install DISPOSABLE_SOURCE_ROOT")
    run(Path(sys.argv[2]).resolve(), sys.argv[1] == "install")
