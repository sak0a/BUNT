"""Compile the offline screen with #64 arithmetic, without running a device or modifying a checkout."""
from pathlib import Path
import subprocess
import sys
import tempfile

base = Path(sys.argv[1]).resolve() / "crates"
here = Path(__file__).resolve().parent
gpu = base / "jaxe-gpu/src"
host = (gpu / "descriptor/host.rs").read_text()
res = (gpu / "resource.rs").read_text()
emit = (base / "jaxe-shader/src/emit/shader.rs").read_text()

def function(text, name):
    i = text.index("fn " + name + "(")
    return text[i:text.index("\n}", i)+2]

def constant(text, name):
    i = text.index("const " + name + ":")
    return text[i:text.index(";",i)+1]

prefix = """
#![allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq,Debug)]
struct DXGI_FORMAT(i32);
const DXGI_FORMAT_UNKNOWN: DXGI_FORMAT = DXGI_FORMAT(0);
const DXGI_FORMAT_R32_TYPELESS: DXGI_FORMAT = DXGI_FORMAT(39);
mod resource {
"""
prefix += "\n".join("pub "+function(res,n) for n in ("element","family"))+"\n}\n"
prefix += "\n".join(function(host,n) for n in ("buffer_view_ok", "raw_window", "elements_inside"))+"\n"
prefix += constant(emit,"CONSTANTS_REACH")+"\n"
prefix += constant((gpu/"byteviews.rs").read_text(),"LIMIT")+"\n"
with tempfile.TemporaryDirectory() as work:
    src = Path(work) / "screen.rs"
    src.write_text(prefix+(here/"screen.rs").read_text())
    exe = Path(work) / "test"
    subprocess.run(["rustc","--edition=2024","-Dwarnings","-C","overflow-checks=yes",src,"-o",exe],check=True)
    subprocess.run([exe],check=True)
