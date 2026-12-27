"""D3D12 replay survey. No resource replacement or attachments to live processes."""
from collections import Counter
import hashlib
import math
import subprocess

from pattern import inspect, require


def leaves(actions):
    for action in actions:
        if action.children:
            yield from leaves(action.children)
        else:
            yield action


def shader(reflection):
    if not reflection or not reflection.rawBytes:
        return None, None
    data = bytes(reflection.rawBytes)
    if not (32 <= len(data) <= 64 << 20 and data[:4] == b'DXBC'
            and int.from_bytes(data[24:28], 'little') == len(data)):
        return None, None
    # Match the #37 bundle's sha256_zero_digest. Ignore only the validator digest.
    return hashlib.sha256(data[:4] + bytes(16) + data[20:]).hexdigest(), data


def mask(rd, state, offset):
    constants = [bytes(p.constants) for p in state.rootSignature.parameters
                 if p.reg == 0 and p.space == 0 and p.constants
                 and p.visibility & rd.ShaderStageMask.Pixel]
    require(len(constants) == 1 and len(constants[0]) >= 4*(offset+1), 'ambiguous PS b0')
    bits = int.from_bytes(constants[0][4*offset:4*offset+4], 'little')
    require(1 <= bits <= 14, 'nonpartial or invalid quad bits')
    return bits


def stencil(bits):
    # PSO comparison, read mask, dynamic reference, as in #38 probe.rs.
    for field, a, b in ((1, 5, 10), (2, 3, 12), (4, 9, 6)):
        if bits in (a, b):
            return ['equal', field, field if bits == b else 0]
    tags = (0, 5, 6, 3)
    if bits in (1, 2, 4, 8):
        return ['equal', 7, tags[bits.bit_length()-1]]
    require(bits in (7, 11, 13, 14), 'unsupported quad')
    return ['unequal', 7, tags[(15 ^ bits).bit_length()-1]]


def screen(rd, d, row, ms, ps, textures):
    """Necessary gates for a hypothetical D32 to private D32S8 bridge."""
    reject = row['blockers'].append
    null = rd.ResourceId.Null()
    om = d.outputMerger
    ds = om.depthStencilState
    rs = d.rasterizer.state
    row['pso'] = str(d.pipelineResourceId)
    if d.predication.resourceId != null:
        reject('predicated')
    if d.pipelineResourceId == null or d.ampShader.resourceId != null:
        reject('pipeline or amplification')
    direction = {rd.CompareFunction.Less: 'lt', rd.CompareFunction.Greater: 'gt'}.get(ds.depthFunction)
    row['direction'] = direction
    if not (ds.depthEnable and ds.depthWrites and not om.depthReadOnly
            and direction and not ds.depthBoundsEnable and not ds.stencilEnable):
        reject('depth or guest stencil')
    views = d.rasterizer.viewports
    if (len(views) != 1 or views[0].minDepth != 0 or views[0].maxDepth != 1
            or rs.fillMode != rd.FillMode.Solid or not rs.depthClip or rs.depthBias
            or rs.slopeScaledDepthBias or rs.forcedSampleCount or rs.shadingRateImage != null
            or rs.conservativeRasterization != rd.ConservativeRaster.Disabled
            or tuple(rs.shadingRateCombiners) != (rd.ShadingRateCombiner.Keep,)*2
            or tuple(rs.baseShadingRate) != (1, 1) or d.rasterizer.sampleMask != 0xffffffff):
        reject('raster or sample mask')
    depth = om.depthTarget
    fmt = depth.format
    tex = textures.get(depth.resource)
    if not (tex and depth.resource != null and fmt.type == rd.ResourceFormatType.Regular
            and fmt.compType == rd.CompType.Depth and fmt.compByteWidth == 4 and fmt.compCount == 1
            and depth.firstMip == depth.firstSlice == 0 and depth.numSlices == 1
            and tex.depth == tex.msSamp == tex.arraysize == tex.mips == 1):
        reject('requires one single-sample D32 surface')
    else:
        row.update(depth=str(depth.resource), width=tex.width, height=tex.height)
    targets = {i: t for i, t in enumerate(om.renderTargets) if t.resource != null}
    blend = om.blendState
    if (blend.alphaToCoverage or not targets or ps.readWriteResources or ms.readWriteResources
            or any(t.systemValue != rd.ShaderBuiltin.ColorOutput for t in ps.outputSignature)
            or set(targets) != {t.semanticIndex for t in ps.outputSignature}):
        reject('shader outputs or writable resources')
    for slot, t in targets.items():
        target = textures.get(t.resource)
        i = slot if blend.independentBlend else 0
        if not (target and target.msSamp == 1 and target.depth == 1 and t.numSlices == 1
                and i < len(blend.blends) and not blend.blends[i].enabled
                and not blend.blends[i].logicOperationEnabled and blend.blends[i].writeMask):
            reject('blend or target')
            break


def survey(rd, c, dump):
    actions = list(leaves(c.GetRootActions()))
    offsets = Counter(a.events[-1].fileOffset for a in actions if a.events)
    textures = {t.resourceId: t for t in c.GetTextures()}
    structured = c.GetStructuredFile()
    bad_state = (not structured or not structured.chunks or
                 any('ExecuteBundle' in ch.name for ch in structured.chunks))
    dynamic_bias = not bad_state and any('RSSetDepthBias' in ch.name for ch in structured.chunks)
    cached, rows = {}, []
    for index, a in enumerate(actions):
        if not a.flags & rd.ActionFlags.MeshDispatch:
            continue
        c.SetFrameEvent(a.eventId, True)
        pipe = c.GetPipelineState()
        ms = pipe.GetShaderReflection(rd.ShaderStage.Mesh)
        ps = pipe.GetShaderReflection(rd.ShaderStage.Pixel)
        ms_id, _ = shader(ms)
        ps_id, raw = shader(ps)
        offset = a.events[-1].fileOffset if a.events else None
        row = dict(event=a.eventId, ordinal=index, mesh=ms_id, pixel=ps_id,
                   alias=not offset or offsets[offset] != 1, blockers=[], mask=None)
        rows.append(row)
        if not ms_id or not ps_id:
            row['blockers'].append('missing shader')
            continue
        if ps_id not in cached:
            try:
                cached[ps_id] = inspect(dump(raw))
            except ValueError as exc:
                cached[ps_id] = None, [str(exc)]
            except subprocess.SubprocessError:
                cached[ps_id] = None, ['disassembly failed']
        word, problems = cached[ps_id]
        row['blockers'].extend(problems)
        if word is None:
            continue
        state = c.GetD3D12PipelineState()
        row['dword'] = word
        try:
            row['mask'] = mask(rd, state, word)
            row['stencil'] = stencil(row['mask'])
        except ValueError as exc:
            row['blockers'].append(str(exc))
        if bad_state:
            row['blockers'].append('unresolved commands')
        row['verify_dynamic_bias'] = dynamic_bias
        screen(rd, state, row, ms, ps, textures)
    require(len({r['event'] for r in rows}) == len(rows), 'duplicate mesh event')
    require(c.GetFatalErrorStatus() == rd.ResultCode.Succeeded, 'fatal replay error')
    return rows


def counters(rd, c, ids):
    gpu = rd.GPUCounter
    kinds = [gpu.PSInvocations, gpu.SamplesPassed, gpu.EventGPUDuration]
    require(all(k in c.EnumerateCounters() for k in kinds), 'missing counter')
    names = dict(zip(map(int, kinds), ('ps', 'samples', 'ns')))
    values = {i: {} for i in ids}
    for r in c.FetchCounters(kinds):
        key = names.get(int(r.counter))
        if key is None or r.eventId not in values:
            continue
        v = values[r.eventId]
        require(key not in v, 'duplicate counter')
        if key == 'ns':
            seconds = r.value.d
            require(math.isfinite(seconds) and 0 <= seconds < 60, 'invalid duration')
            v[key] = round(seconds*1e9)
        else:
            value = r.value.u64
            require(0 <= value < (1 << 64)-1, 'invalid count')
            v[key] = value
    require(c.GetFatalErrorStatus() == rd.ResultCode.Succeeded, 'fatal counter replay error')
    return values


def measure(rd, c, dump, count):
    api = c.GetAPIProperties()
    require(api.pipelineType == api.localRenderer == rd.GraphicsAPI.D3D12, 'D3D12 replay required')
    rows = survey(rd, c, dump)
    report = dict(rows=rows, vendor=str(api.vendor), counters='off')
    if not count:
        return report
    require(not api.degraded and api.vendor not in (rd.GPUVendor.Software, rd.GPUVendor.Unknown),
            'hardware counters require a non-degraded physical replay device')
    ids = [r['event'] for r in rows if not r['alias']]
    if not ids:
        report['counters'] = 'no distinct mesh commands'
        return report
    a, b = counters(rd, c, ids), counters(rd, c, ids)
    for r in rows:
        if r['alias']:
            continue
        first, second = a[r['event']], b[r['event']]
        r['runs'] = [first, second]
        if (len(first) == len(second) == 3 and first['ps'] == second['ps']
                and first['samples'] == second['samples'] and (first['ps'] or not first['samples'])
                and min(first['ns'], second['ns']) > 0):
            r.update(ps=first['ps'], samples=first['samples'], ns=[first['ns'], second['ns']])
    # Zero in one event is valid. An all-zero channel without a positive control isn't evidence.
    confirmed = any(r.get('ps') and r.get('samples') for r in rows)
    report['counters'] = 'paired' if confirmed else 'no positive control'
    return report
