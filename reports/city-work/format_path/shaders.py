"""Compile-only DXC and RADV null screen, using the companion compiler kit."""
from pathlib import Path
import tempfile
import os
import subprocess as sp
import sys
import shutil
import csv

here = Path(__file__).resolve().parent
tools = Path(sys.argv[1]).resolve(strict=True)
icd = Path(sys.argv[2]).resolve(strict=True)
sys.path.insert(0,str(tools))
from probe import check, driver, spv

def main():
    shutil.copy(tools/"control.spv", "control.spv")
    shutil.copy(tools/"probe", "probe")
    table=csv.writer(sys.stdout,lineterminator="\n")
    keys=["Instructions","Code size","first","format_x","scalar_buf","vector_buf","VGPRs","SGPRs","LDS size","Scratch size","sha256"]
    table.writerow(["route","stride","driver","target","wave","dxil"]+keys)
    names=["typed","exact","biased","fed","fed_fold","typed_fold","exact_fold"]
    ref={}
    for mode,name in enumerate(names):
        for stride in ([0] if mode in (0,5) else [4,8,12,16]):
            out=f"{name}-{stride}.dxil"
            sp.run(["dxc","-T","ms_6_6","-E","main","-DMODE="+str(mode),"-DSTRIDE="+str(stride),here/"route.hlsl","-Fo",out],check=True)
            sp.run(["dxv",out],stdout=sp.DEVNULL,check=True)
            dxil=sp.check_output(["dxc","-dumpbin",out],text=True).split("define void @main() {\n")[1].split("\n}")[0]
            count=sum(bool(l.partition(";")[0].strip()) for l in dxil.splitlines())
            check(dxil.count("@dx.op.waveReadLaneFirst.i32(")==1 and " phi " in dxil, "shape")
            check(dxil.count("@dx.op.rawBufferLoad.i32(") == (1 if mode in (0,5) else 2), "loads")
            for kind in ("ssbo","texel"):
                stem=f"{name}-{stride}-{kind}"
                sp.run([tools/"convert",out,stem+".spv",kind],check=True)
                spv(stem)
                for target in ("navi21","navi31","gfx1201"):
                    for wave in (64,32):
                        m,_=driver(icd,stem,target,wave,kind)
                        pixel=ref.setdefault((kind,target,wave),m["pixel"])
                        check(pixel==m["pixel"], "pixel")
                        table.writerow([name,stride,kind,target,wave,count]+[m[k] for k in keys])

with tempfile.TemporaryDirectory() as work:
    os.chdir(work)
    main()
