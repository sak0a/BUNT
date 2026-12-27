"""Build a GPU-free replay from the current checkout. No third-party modules."""
import argparse
import os
from functools import lru_cache
from hashlib import sha256
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
SRC = HERE.parents[1] / "crates/jaxe-gpu/src"
BASE = "703aff4925589195a9a1145e29b9709be2002028"


def build(out, arm):
    out.mkdir(exist_ok=True, parents=True)

    @lru_cache(None)
    def read(file):
        path = SRC / (file + ".rs")
        if arm == "base":
            name = path.relative_to(HERE.parents[1]).as_posix()
            return subprocess.check_output(
                ["git", "show", f"{BASE}:{name}"], cwd=HERE, text=True
            )
        return path.read_text()

    def part(file, start, end=None):
        source = read(file)
        i = source.index(start)
        return source[i:source.index(end, i + len(start)) if end else None]

    noted = "list/noted"
    pieces = {
        "capture": part("rootsize", "use std::cell::Cell;", "/// Diagnostics: a bind as"),
        "tables": part("tablefill", "/// What describes a table bound", "/// An entry's class")
            + part("tablefill", "thread_local! {", "/// The title has filled")
            + part("tablefill", "pub(crate) fn noted(", "/// What describes `table`"),
        "latch": part("readers", "pub(crate) struct Latch", "#[cfg(test)]"),
        "words": part("draw", "/// Inline-first buffer", "static REC_PARTS"),
        "slots": part("draw", "/// The view table a root parameter", "/// What an entry's word"),
        "set": part("draw", "fn set(roots:", "impl State {"),
        "setters": part("draw", "    fn roots(&mut", "    #[inline]\n    pub(crate) fn set_vertex_buffers")
            + part("draw", "    fn roots_ref(", "    /// Mirrors and makes readable")
            + part("draw", "    fn user_value(", "    /// The title address of the ray-tracing"),
        "profile": part("list", "static STATE_LOCK_TSC", "/// [`with_state`]")
            + part("list", "#[inline(always)]\nfn with_state(", "/// The submission of")
            + part("list", "pub(crate) fn host_list<'a>", "/// All the host lists"),
        "counters": part("prof", "use std::sync::atomic", "/// Reads")
            + part("prof", "#[inline(always)]\npub(crate) fn on()"),
        "size": part("list", "    pub(super) fn root_size(", "    /// Root shader resource and unordered access"),
        "stream": part(noted, "const CHUNK:", "/// Whether list calls")
            + part(noted, "/// A list's calls not yet made.", "/// The report line"),
        "args": part(noted, "/// An argument as a word", "/// A call with plain arguments"),
        "bind": part(noted, "/// With the note the fill", 'extern "system" fn index_buffer'),
        "groups": part(noted, "/// The count, the groups", 'extern "system" fn blend_factor'),
        "close": part(noted, 'extern "system" fn closed(', "/// The methods written down"),
        "pair": part("list/noted/mesh_pair", "fn extend(", "unsafe fn single("),
    }
    source = (HERE / "replay.rs").read_text()
    for key, code in pieces.items():
        marker = "// include " + key + "\n"
        assert source.count(marker) == 1, key
        source = source.replace(marker, code + "\n")
    # Trace the arguments of every real setter, including overwritten slots.
    # This instrumentation is absent from the timing build.
    for name, args in [("set_table_as", "handle, filled"), ("set_view", "address, size")]:
        i = source.index("{", source.index(f"pub(crate) fn {name}(")) + 1
        trace = f'#[cfg(verify)] println!("{name} {{:?}}", (compute, slot, {args}));'
        source = source[:i] + trace + source[i:]
    path = out / "fixture.rs"
    path.write_text(source)
    ext = ".exe" if os.name == "nt" else ""
    for name in ("check", "time"):
        exe = out / (name + ext)
        args = ["rustc", "+1.98.1", "--edition=2024", "-O", "-C", "codegen-units=1", path.name, "-o", exe.name]
        if name == "check":
            args += ["--cfg", "verify"]
        if arm == "batch":
            args += ["--cfg", 'feature="batch-root-replay"']
        subprocess.run(args, cwd=out, check=True)
        print(arm, name, sha256(exe.read_bytes()).hexdigest())
    return subprocess.check_output([out / ("check" + ext)], timeout=30)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    out = parser.parse_args().out.resolve()
    if HERE.parents[1] in (out, *out.parents):
        parser.error("Choose an output directory outside this checkout.")
    base = build(out / "base", "base")
    for arm in ("off", "batch"):
        candidate = build(out / arm, arm)
        if candidate != base:
            raise SystemExit(f"{arm} replay differs from reference")
    print("Matched output", len(base.splitlines()), "lines", sha256(base).hexdigest())
