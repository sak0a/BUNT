"""Re-emit #69 and the two valid-only variants. Run from a complete BUNT checkout."""
import csv
import os
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import sys
from check import HERE, MODES, require, verify


def run(tree, tools, lvp, radv, out):
    require(not out.exists() and not out.is_relative_to(tree), "use new external scratch")
    out.mkdir(parents=True)
    kit = tree/"reports/pixel-root"
    sys.path.insert(0, str(kit))
    import emit
    import replay
    lib = runpy.run_path(str(tree/"reports/city-bindings/pixel_emit/run.py"))
    original = out/"baseline"
    sp.run([sys.executable, "-B", kit/"emit.py", tree, original], check=True)
    replay.run(tree, original/"amd", tools, lvp, radv, out/"direct")
    sp.run([sys.executable, "-B", kit/"verify.py", tree, out/"direct"], check=True)
    b = original/"build"
    src = b/"crates/jaxe-shader/src/emit"
    # Both variants enter only after #69 has checked its pins and the access graph.
    shutil.copyfile(HERE/"valid.rs", src/"valid.rs")
    with (src/"bitcode.rs").open("a") as f:
        f.write('\n#[cfg(test)]\ninclude!("valid.rs");\n')
    emit.replace(src/"shader.rs", 'self.m.direct_fixture();', '''{
            self.m.direct_fixture();
            self.m.verified_payload_fixture(std::env::var("VALID_SLOT").unwrap()=="host");
        }''')
    emit.replace(src/"wave_guest.rs", 'b"'+emit.ABI.decode().strip()+'\\n" as &[u8]',
                 '''if std::env::var("VALID_SLOT").unwrap()=="host" {
            b"BUNT_VALID_OFFSET_V2 host_slot\\n" as &[u8]
        } else {
            b"BUNT_VALID_OFFSET_V2 retained_slot\\n" as &[u8]
        }''')
    pack = (kit/"draw.inc").read_text().split("    assert(guarded && indexed);")[0]
    for mode in MODES:
        os.environ["VALID_SLOT"] = mode
        probe = out/("fixture-"+mode)
        probe.mkdir()
        (probe/"draw.inc").write_text(pack + "    constexpr bool host_slot=" +
            str(mode=="host").lower() + ";\n" + (HERE/"draw.inc").read_text())
        shutil.copyfile(HERE/mode/"pins.csv", probe/"pins.csv")
        with (probe/"pins.csv").open(newline="") as f:
            pins = dict(csv.reader(f))
        # Supply this test's input files to the unchanged #69 replay.
        replay.HERE = probe
        replay.ABI = f"BUNT_VALID_OFFSET_V2 {mode}_slot\n".encode()
        for profile in ("amd", "generic", "rdna2"):
            dest = probe/profile/"direct"
            lib["emit"](b, dest, profile)
            for name in sorted(lib["EXPECTED"]):
                f = dest/name
                prior = original/profile/"control"/name
                active = profile=="amd" and name in emit.PINS
                abi = f.with_suffix(".abi")
                require(abi.exists()==active, name)
                if not active:
                    require(f.read_bytes()==prior.read_bytes(), name)
                    continue
                require(abi.read_bytes()==replay.ABI and emit.digest(f)==pins[name], name)
                sp.run(["dxc", "-dumpbin", "-verifyrootsignature", original/"owner.root", f], check=True)
                _, old = lib["dump"](original/profile/"direct"/name)
                _, new = lib["dump"](f)
                check = "\n".join(new)
                require(not any(x in check for x in ("br ", "phi ", "dx.op.binary.i32")), name)
                require(("1023" in check)==(mode=="retained"), name)
                require(check.count("dx.op.rawBufferLoad.f32")==1 and
                        check.count("dx.op.createHandleFromHeap")==1, name)
                # Same position, root load and discard up to the slot input.
                length = 17 if "masked" in name else 7
                require(old[:length]==new[:length], (name, "prefix changed"))
                print(mode, name, len(new), "DXIL operations")
        shutil.copytree(original/"amd/control", probe/"amd/control")
        replay.run(tree, probe/"amd", tools, lvp, radv, out/mode)
    verify(tree, out)


if __name__ == "__main__":
    if len(sys.argv)!=6:
        raise SystemExit("run.py CHECKOUT PIXEL_TOOLS LVP_ICD RADV_ICD FRESH_OUT")
    run(*(Path(x).resolve() for x in sys.argv[1:]))
