"""Linux portable checks. No device, D3D12 calls or live descriptors."""
from pathlib import Path
import subprocess as sp
import sys
import tempfile
from setup import HERE, SRC, patch


def check(repo, out):
    patch(repo, out)
    src = out / SRC
    host = (src / "host.rs").read_text()
    draw = (src / "draw.rs").read_text()
    make = (src / "pipeline/host.rs").read_text()
    def one(content, needle):
        if content.count(needle) != 1:
            raise ValueError(f"expected exactly one {needle}")
    for kind in ("draw", "indexed", "mesh", "indirect"):
        one(draw, f'list.city_row("{kind}", self.city.as_ref(),')
    one(draw, 'self.city = Some(self.screen69(p));')
    one(draw, 'kind, max, counter.is_some(),')
    one(draw, 'list.city_row("indirect", self.city.as_ref(), false, Some(submission));')
    one(draw, 'DRAW | INDEXED => self.prepare(list, kind == INDEXED),')
    one(draw, 'MESH => self.prepare_for(list, false, true),')
    signature = draw.split('fn host_signature_made(')[1].split('Some(signature)\n}')[0]
    for needle in ('NumArgumentDescs: 1,', 'Type: D3D12_INDIRECT_ARGUMENT_TYPE(kind as i32),',
                   'None::<&ID3D12RootSignature>'):
        one(signature, needle)
    if 'seen.host = "indirect"' in host:
        raise ValueError("lost binding verdict")
    one(host, "self.city.lock().unwrap_or_else(|e| e.into_inner()).clear();")
    one(host, "if n == usize::MAX {")
    one(host, "emit(&stamps);")
    one(host, "runs[i].slowest(frequency, usize::MAX)")
    one(make, 'city: selection::select(&bound, false, quad_stage.is_some()),')
    if make.count('city: selection::select(&bound, probe.is_some(), quad_stage.is_some()),')!=2:
        raise ValueError("unexpected pipeline selectors")
    for name in ["binding.rs", "pipeline/selection.rs", "descriptor/slot.rs", "descriptor/capture.rs"]:
        (out / Path(name).name).write_text((src/name).read_text())
    writer = (src/"city69.rs").read_text().split("fn session()")[0].replace("use std::sync::{Mutex, OnceLock};", "")
    (out/"city69.rs").write_text(writer + (HERE/"records.rs").read_text())
    start = host.index("    pub(crate) fn city_row(")
    stop = host.index("\n    }", start) + len("\n    }")
    (out / "hook.rs").write_text("impl List {\n" + host[start:stop] + "\n}\n")
    (out/"fixture.rs").write_text((HERE/"fixture.rs").read_text())
    sp.run(["rustc", "--edition=2024", "-O", "--cfg", 'feature="city-screen"', "fixture.rs"],cwd=out,check=True)
    sp.run([out/"fixture"],cwd=out,check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        check(Path(sys.argv[1]).resolve(), Path(tmp).resolve())
