# SPDX-License-Identifier: GPL-3.0-or-later
"""How often each part of a program runs on a scene: dyn.count(job, spv, groups) -> dict of executed operations.

Every basic block of the SPIR-V gets a counter for each thread. A wave of 32 (threads 32k..32k+31 of a group in their
order) runs a block as often as the lane that runs it most often, as a card does. Kinds are SPIR-V operations, after
DXC's -O3 and before a driver's own work: compare old with new, do not read them as machine instructions.
  lane:  what the threads did, per thread     wave:  what the waves had to run, per wave
"""
import re, subprocess, sys
import numpy as np
import hx

KINDS = [("tex sample/gather", r"OpImage(SparseS|S)ample|OpImage\w*Gather"), ("tex load", r"OpImage(Read|Fetch)"), ("tex store", r"OpImageWrite"), ("atomic", r"OpAtomic"),
         ("trace", r"OpRayQueryProceed"), ("trans", r"OpExtInst .* (Sqrt|InverseSqrt|Exp2?|Log2?|Pow|Sin|Cos|Tan|Acos|Asin|Atan2?)\b|OpF(Div|Rem|Mod)|Op[US](Div|Rem|Mod)"),
         ("barrier", r"OpControlBarrier"), ("wave op", r"OpGroupNonUniform")]

def count(job, spv, groups, detail=False, tag="dyn"):
    t = hx.dis(spv); L = t.splitlines()
    ty = {m[2] + "|" + m[3].strip(): m[1] for m in (re.match(r"\s*(%\S+) = (OpType\w+)(.*)", l) for l in L) if m}
    size = [int(x) for x in re.search(r"OpExecutionMode %\S+ LocalSize (\d+) (\d+) (\d+)", t).groups()]; per = size[0] * size[1] * size[2]
    built = {b: v for v, b in re.findall(r"OpDecorate (%\S+) BuiltIn (\w+)", t)}
    dec, types, names = ["OpDecorate %zz_arr ArrayStride 4", "OpDecorate %zz_st Block", "OpMemberDecorate %zz_st 0 Offset 0", "OpDecorate %zz_buf DescriptorSet 3", "OpDecorate %zz_buf Binding 0"], [], ["%zz_buf"]
    uint = ty.get("OpTypeInt|32 0") or "%zz_uint"
    if uint == "%zz_uint": types.append("%zz_uint = OpTypeInt 32 0")
    v3 = ty.get("OpTypeVector|" + uint + " 3") or "%zz_v3"
    if v3 == "%zz_v3": types.append(f"%zz_v3 = OpTypeVector {uint} 3")
    types += [f"%zz_arr = OpTypeRuntimeArray {uint}", "%zz_st = OpTypeStruct %zz_arr", "%zz_pst = OpTypePointer StorageBuffer %zz_st", f"%zz_pu = OpTypePointer StorageBuffer {uint}", "%zz_buf = OpVariable %zz_pst StorageBuffer", f"%zz_pv = OpTypePointer Private {uint}", "%zz_base = OpVariable %zz_pv Private"]
    names.append("%zz_base")
    g = [groups] if isinstance(groups[0], int) else list(groups); assert len(g) == 1, "one dispatch at a time"; g = g[0]
    for b, tv in (("WorkgroupId", v3), ("LocalInvocationIndex", uint)):
        if b not in built:
            built[b] = f"%zz_{b}"; dec.append(f"OpDecorate %zz_{b} BuiltIn {b}"); types += [f"%zz_p{b} = OpTypePointer Input {tv}", f"%zz_{b} = OpVariable %zz_p{b} Input"]; names.append(f"%zz_{b}")
    consts = {}
    def c(n):
        if n not in consts: consts[n] = f"%zz_c{n}"; types.insert(1 if types[0].startswith("%zz_uint") else 0, f"%zz_c{n} = OpConstant {uint} {n}")
        return consts[n]
    entry = re.search(r"OpEntryPoint GLCompute (%\S+)", t).group(1); body, blocks, ids, lines = [], [], 0, []
    fn = None; wait = False; first = False; nb = sum(1 for l in L if re.match(r"\s*%\S+ = OpLabel", l))
    def bump(k):
        nonlocal ids; i = ids = ids + 1
        return [f"%zzb{i} = OpLoad {uint} %zz_base", f"%zza{i} = OpIAdd {uint} %zzb{i} {c(k)}", f"%zzp{i} = OpAccessChain %zz_pu %zz_buf {c(0)} %zza{i}", f"%zzv{i} = OpLoad {uint} %zzp{i}", f"%zzw{i} = OpIAdd {uint} %zzv{i} {c(1)}", f"OpStore %zzp{i} %zzw{i}"]
    at = None
    for l in L:
        s = l.strip(); m = re.match(r"(%\S+) = OpFunction ", s)
        if s.startswith("OpEntryPoint"): l = l + " " + " ".join(names + [])
        if m: fn = m[1]; first = True
        if at is None and m: at = len(body)
        if wait and not re.match(r"%\S+ = Op(Phi|Variable)|OpLine|OpNoLine", s):
            if first and fn == entry:
                body += [f"%zzg = OpLoad {v3} {built['WorkgroupId']}", f"%zzgx = OpCompositeExtract {uint} %zzg 0", f"%zzgy = OpCompositeExtract {uint} %zzg 1", f"%zzgz = OpCompositeExtract {uint} %zzg 2",
                         f"%zzt0 = OpIMul {uint} %zzgz {c(g[1])}", f"%zzt1 = OpIAdd {uint} %zzt0 %zzgy", f"%zzt2 = OpIMul {uint} %zzt1 {c(g[0])}", f"%zzt3 = OpIAdd {uint} %zzt2 %zzgx", f"%zzt4 = OpIMul {uint} %zzt3 {c(per)}",
                         f"%zzl = OpLoad {uint} {built['LocalInvocationIndex']}", f"%zzt5 = OpIAdd {uint} %zzt4 %zzl", f"%zzt6 = OpIMul {uint} %zzt5 {c(nb)}", "OpStore %zz_base %zzt6"]
            first = False; body += bump(len(blocks) - 1); wait = False
        if re.match(r"%\S+ = OpLabel", s): blocks.append({}); lines.append([]); wait = True
        elif blocks and s and not re.match(r"Op(Line|NoLine|SelectionMerge|LoopMerge|FunctionEnd|Store|Return|Branch\b)|%\S+ = Op(Phi|Variable|AccessChain|Load|CompositeExtract|CompositeConstruct|CopyObject|Bitcast|SampledImage|Function\b|FunctionParameter|ConvertUToAccel)|%\S+ = OpUndef", s):
            k = next((n for n, r in KINDS if re.search(r, s)), "alu"); blocks[-1][k] = blocks[-1].get(k, 0) + 1; lines[-1].append(s)
        elif blocks and (m := re.match(r"%\S+ = OpLoad \S+ (%\S+)", s)): loads_from = m[1]; blocks[-1].setdefault("_load", []).append(loads_from)
        elif blocks and s.startswith("OpStore"): blocks[-1].setdefault("_store", []).append(s.split()[1])
        body.append(l)
    # loads and stores by what they touch
    chain = {m[1]: m[2] for m in re.finditer(r"(%\S+) = Op(?:InBounds)?AccessChain %\S+ (%\S+)", t)}; var = {m[1]: m[2] for m in re.finditer(r"(%\S+) = OpVariable %\S+ (\w+)", t)}
    def where(p):
        while p in chain: p = chain[p]
        return var.get(p, "?")
    for b in blocks:
        for key, n in (("_load", "load"), ("_store", "store")):
            for p in b.pop(key, []):
                w = {"StorageBuffer": f"buffer {n}", "Workgroup": f"lds {n}", "Uniform": "constant", "UniformConstant": "descriptor"}.get(where(p))
                if w: b[w] = b.get(w, 0) + 1
    fi = next(i for i, l in enumerate(body) if re.match(r"\s*%\S+ = OpFunction ", l)); di = next(i for i, l in enumerate(body) if re.match(r"\s*(OpDecorate|OpMemberDecorate) ", l)) if "OpDecorate" in t else fi
    body[fi:fi] = types; body[di:di] = dec
    out = hx.CACHE / f"{tag}{hx.os.getpid()}.spv"; r = subprocess.run(["spirv-as", "--target-env", "vulkan1.3", "-", "-o", str(out)], input="\n".join(body), text=True, capture_output=True)
    if r.returncode: raise RuntimeError(r.stderr[:2000])
    n = g[0] * g[1] * g[2] * per; job.buffer("zz_count", np.zeros(n * nb, np.uint32)); mark = len(job.lines); job.root(3, 0, "zz_count")
    try: r = job.run(str(out), g, ["zz_count"], tag=tag)["zz_count"].reshape(n, nb)
    finally: del job.lines[mark - 1:]; hx._types.pop(str(out), None)
    w = r.reshape(-1, min(32, per), nb).max(1); lane, wave = {}, {}
    for i, b in enumerate(blocks):
        for k, v in b.items(): lane[k] = lane.get(k, 0) + v * r[:, i].sum() / n; wave[k] = wave.get(k, 0) + v * w[:, i].sum() / len(w)
    res = {"lane": {k: round(float(v), 2) for k, v in sorted(lane.items())}, "wave": {k: round(float(v), 2) for k, v in sorted(wave.items())}, "threads": n, "waves": len(w)}
    if detail: res["blocks"] = [dict(b, lanes=int(r[:, i].sum()), waves=int(w[:, i].sum()), first=lines[i][:3]) for i, b in enumerate(blocks)]
    return res
