"""Run the unfiltered shader tests with the test-only rewrite compiled but inactive."""
import os
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent


def run(tree, out):
    # Independent workspace. Only the two changed translator files need
    # to be present in src. The emission driver and its environment
    # variable belong to the separate fixture, never the translator.
    base = runpy.run_path(str(tree / "reports/city-bindings/pixel_emit/run.py"))
    build = out / "build"
    out.mkdir(parents=True)
    base["prepare"](tree, build)
    rel = Path("crates/jaxe-shader/src/emit")
    src = build / rel
    (src / "wave_guest.rs").rename(out / "wave_guest.rs")
    shutil.copyfile(tree / rel / "mod.rs", src / "mod.rs")
    with (src / "bitcode.rs").open("a") as f:
        f.write("\n" + (HERE / "fold.rs").read_text())
    marker = "        let mut resources = None;"
    code = (src / "shader.rs").read_text()
    if code.count(marker) != 1:
        raise ValueError("unexpected emission path")
    (src / "shader.rs").write_text(code.replace(
        marker, "        #[cfg(test)]\n        self.m.direct_fixture();\n" + marker))
    # Drop only the obsolete source alias. Keep the upstream key tests intact.
    keys = src.parent / "key_sources.rs"
    text = keys.read_text()
    start = text.index('    Kept {\n        path: "emit/shader.rs",')
    end = text.index("\n    },", start) + len("\n    },\n")
    keys.write_text(text[:start] + text[end:])
    shutil.copytree(tree / "shaders/replace", build / "shaders/replace")
    env = {k: v for k, v in os.environ.items() if not k.startswith("JAXE_")}
    env.pop("CARGO_ENCODED_RUSTFLAGS", None)
    env.update(RUSTFLAGS=f"-Clink-arg={build}/linux.o", CARGO_BUILD_JOBS="2",
               CARGO_TARGET_DIR=str(build/"target"), CARGO_PROFILE_TEST_DEBUG="0", CARGO_INCREMENTAL="0")
    common = ["--config", 'profile.dev.package."*".opt-level=0', "--offline", "-p", "jaxe-shader"]
    sp.run(["cargo", "test", *common, "--lib"], env=env, cwd=build, check=True)
    sp.run(["cargo", "check", *common, "--locked", "--target", "x86_64-pc-windows-msvc",
            "--features", "blake3/pure,host", "--tests"], env=env, cwd=build, check=True)


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
