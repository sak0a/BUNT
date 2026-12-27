"""Generate a diagnostic patch outside BUNT. No checkout writes or game launch."""
import argparse
import difflib
import hashlib
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[2]
ZONES = "crates/jaxe-gpu/src/cardzones.rs"
LOD = "crates/jaxe-shader/tests/amd_lod.rs"


def require(ok, what):
    if not ok:
        raise ValueError(what)


def pinned(path, digest):
    text = (ROOT/path).read_text(encoding="utf-8")
    require(hashlib.sha256(text.encode()).hexdigest() == digest, f"review changed {path}")
    return text


def pairs():
    src = pinned(LOD, "ffb1495b75186f404aebf9620b03d2c6561f11263ee0b63ab4d4ede586c04979")
    entries = re.findall(r'\("([a-f0-9]{16})", "([a-f0-9]{16})"\)', src.split("];", 1)[0])
    require(len(entries) == len(set(entries)) == 15, "expected 15 distinct reference pairs")
    return [f"mesh {m} + pixel {p}" for m, p in entries]


def stock():
    return pinned(ZONES, "23e28cf04c29948756b139ee600730dd704d3d34146049ec813008513ef3eccf")


def helper():
    literals = "\n".join(f'        "{name}",' for name in pairs())
    return r'''// Diagnostic only. Scan existing aggregate names once per report, before top-ten truncation.
// These names identify programs, not a PSO variant or an executed output count.
fn mesh_screen(sums: &std::collections::HashMap<String, Sum>) -> [u64; 4] {
    const SCREEN: [&str; 15] = [
@PAIRS@
    ];
    let mut ticks = [0u64; 4];
    for (name, s) in sums {
        let Some(stages) = name.strip_prefix(DRAWS) else { continue };
        let bin = if SCREEN.contains(&stages) {
            0
        } else if stages.starts_with("mesh ") {
            1
        } else if stages.starts_with("vertex ") {
            2
        } else {
            3
        };
        ticks[bin] += s.ticks;
    }
    ticks
}

'''.replace("@PAIRS@", literals)


def patched():
    src = stock()
    anchor = "/// Adds a landed list's stretches"
    start = "    for queue in 0..2 {\n        let hz ="
    report = "            let [draw, barrier, layer, start, title, other] = buckets.map(ms);"
    end = "        FULL.swap(0, Ordering::Relaxed);"
    for item in (anchor, start, report, end):
        require(src.count(item) == 1, f"changed report anchor {item}")
    src = src.replace(anchor, helper()+anchor)
    src = src.replace(start, "    let mut screen = None;\n"+start)
    src = src.replace(report, '''            if queue == crate::queues::GRAPHICS {
                screen = Some((hz, buckets[0], mesh_screen(&sums)));
            }
'''+report)
    return src.replace(end, '''        let lost = FULL.swap(0, Ordering::Relaxed);
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let (hz, draw_ticks, [pairs, other_mesh, vertex, unknown]) = screen.unwrap_or_default();
        tracing::info!(
            "mesh-count-screen-v1 {seq} {hz} {lost} {draw_ticks} {pairs} {other_mesh} {vertex} {unknown}"
        );''')


def write_patch(path):
    require(not path.resolve().is_relative_to(ROOT), "choose a new path outside the checkout")
    diff = difflib.unified_diff(stock().splitlines(True), patched().splitlines(True),
                               fromfile="a/"+ZONES, tofile="b/"+ZONES)
    with path.open("x", encoding="utf-8", newline="\n") as f:
        f.writelines(diff)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("patch", type=Path)
    write_patch(p.parse_args().patch)
