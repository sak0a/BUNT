"""Private D3D12 capture census and optional same-capture substitution experiment."""
import hashlib
import json
import math
from pathlib import Path
from collections import Counter

import geometry
from geometry import require

TARGETS = {'trees': ('8f690b0f5dbbce02', '271a87c54ac648a5'),
           'water': ('9bfc2a16c35cb95b', '6590393ed93ff071')}


# RenderDoc caches MeshOut allocations across events. Limit work per census
# before instrumenting a dispatch. This is not a bound on total replay memory.
MAX_GROUPS = 65536


def sha(data):
    return hashlib.sha256(data).hexdigest()


def identity(data):
    # Compare every byte except the container's validator digest. Never change a replay binary.
    require(data[:4] == b'DXBC' and len(data) >= 32 and
            int.from_bytes(data[24:28], 'little') == len(data), 'unexpected shader container')
    return sha(data[:4] + bytes(16) + data[20:])


def load_bundle(path):
    manifest = json.loads(path.read_text(encoding='utf-8'))
    pair = manifest['pair']
    require(manifest['schema'] == 'mesh-bundle-v1' and pair in TARGETS and
            (manifest['mesh'], manifest['pixel']) == TARGETS[pair], 'wrong bundle or material')
    require(manifest['status'] in ('ready', 'rejected', 'unavailable'), 'missing material')
    codes = {}
    for key, entry in manifest['modules'].items():
        require(key in ('ms', 'ps', 'ps_quad', 'ms_lt', 'ms_gt'), 'unexpected module')
        file = path.parent / entry['file']
        require(file.resolve().parent == path.resolve().parent and file.is_file() and
                file.stat().st_size <= 64 << 20, 'expected a local bundle file')
        data = file.read_bytes()
        require(sha(data) == entry['sha256'] and identity(data) == entry['sha256_zero_digest'],
                'bundle digest mismatch')
        codes[key] = data
    require('ms' in codes and ('ps' in codes or 'ps_quad' in codes), 'incomplete original shaders')
    if manifest['status'] == 'ready':
        require(len({identity(codes[k]) for k in ('ms', 'ms_lt', 'ms_gt')}) == 3,
                'missing distinct candidates')
    return manifest, codes


def actions(rd, tree):
    for action in tree:
        if action.children:
            yield from actions(rd, action.children)
        elif action.flags & rd.ActionFlags.MeshDispatch:
            yield action


def shader_id(reflection):
    if reflection is None or not reflection.rawBytes:
        return None
    return identity(bytes(reflection.rawBytes))


def screen(rd, d, ms, ps, textures):
    """Necessary conditions only. Reflection cannot establish pixel shader purity."""
    null = rd.ResourceId.Null()
    om = d.outputMerger
    ds = om.depthStencilState
    rs = d.rasterizer.state
    errors = []
    direction = {rd.CompareFunction.Less: 'lt', rd.CompareFunction.Greater: 'gt'}.get(ds.depthFunction)
    if not (ds.depthEnable and ds.depthWrites and not om.depthReadOnly and direction
            and not ds.depthBoundsEnable and not ds.stencilEnable):
        errors.append('depth test')
    if d.ampShader.resourceId != null:
        errors.append('amplification')
    views = d.rasterizer.viewports
    if len(views) != 1 or views[0].minDepth != 0 or views[0].maxDepth != 1:
        errors.append('viewport')
    if (rs.fillMode != rd.FillMode.Solid or not rs.depthClip or rs.depthBias or
            rs.slopeScaledDepthBias or rs.forcedSampleCount or
            rs.conservativeRasterization != rd.ConservativeRaster.Disabled or
            rs.shadingRateImage != null or tuple(rs.baseShadingRate) != (1, 1) or
            d.rasterizer.sampleMask & 1 == 0):
        errors.append('rasterization')
    blend = om.blendState
    if blend.alphaToCoverage or any(b.enabled or b.logicOperationEnabled for b in blend.blends):
        errors.append('blend')
    depth = om.depthTarget
    if not (depth.resource != null and depth.format.type == rd.ResourceFormatType.Regular and
            depth.format.compType == rd.CompType.Depth and depth.format.compByteWidth == 4 and
            depth.format.compCount == 1):
        errors.append('depth format')
    targets = [(i, t) for i, t in enumerate(om.renderTargets) if t.resource != null]
    if not targets or ps is None or ms.readWriteResources or ps.readWriteResources:
        errors.append('unbound material or writable resources')
    elif (any(p.systemValue != rd.ShaderBuiltin.ColorOutput for p in ps.outputSignature) or
          any(p.systemValue not in (rd.ShaderBuiltin.Position, rd.ShaderBuiltin.IsFrontFace)
              for p in ps.inputSignature)):
        errors.append('material semantics')
    if ps is not None:
        slots = {p.semanticIndex for p in ps.outputSignature if p.systemValue == rd.ShaderBuiltin.ColorOutput}
        if not slots or slots != {i for i, _ in targets}:
            errors.append('output slots')
        for i in slots:
            index = i if blend.independentBlend else 0
            if index >= len(blend.blends) or not blend.blends[index].writeMask:
                errors.append('write mask')
                break
    targets.append((8, depth))
    views = []
    for slot, t in targets:
        texture = textures.get(t.resource)
        if not texture or texture.msSamp != 1 or texture.depth != 1 or t.numSlices != 1:
            errors.append('target layout')
            break
        views.append((slot, t.resource, t.firstMip, t.firstSlice))
    return direction, errors, views


def target_hashes(rd, controller, views):
    out = []
    for slot, resource, mip, layer in views:
        sub = rd.Subresource()
        sub.mip, sub.slice = mip, layer
        data = controller.GetTextureData(resource, sub)
        require(data, 'unreadable color or depth')
        out.append((slot, str(resource), mip, layer, sha(bytes(data))))
    return out


def census(rd, c, manifest, codes, read_outputs):
    textures = {t.resourceId: t for t in c.GetTextures()}
    expected = identity(codes['ms'])
    pixels = {identity(code): tag for tag, code in codes.items() if tag in ('ps', 'ps_quad')}
    mesh = list(actions(rd, c.GetRootActions()))
    # RenderDoc reports the PSO bias, which can differ from dynamic state.
    # A missing structured file cannot disprove use of RSSetDepthBias.
    structured = c.GetStructuredFile()
    bias_unknown = (not structured or not structured.chunks or
                    any('RSSetDepthBias' in chunk.name for chunk in structured.chunks))
    bundles = bool(structured and any('ExecuteBundle' in chunk.name for chunk in structured.chunks))
    remaining = MAX_GROUPS
    require(len({a.eventId for a in mesh}) == len(mesh), 'duplicate mesh event')
    offsets = Counter(a.events[-1].fileOffset for a in mesh if a.events)
    rows, sources, targets = [], {}, {}
    unknown = 0
    for a in mesh:
        c.SetFrameEvent(a.eventId, True)
        pipe = c.GetPipelineState()
        ms = pipe.GetShaderReflection(rd.ShaderStage.Mesh)
        if ms is None or not ms.rawBytes:
            unknown += 1
            continue
        if shader_id(ms) != expected:
            continue
        ps = pipe.GetShaderReflection(rd.ShaderStage.Pixel)
        variant = pixels.get(shader_id(ps))
        direction, blockers, views = screen(rd, c.GetD3D12PipelineState(), ms, ps, textures)
        sources[a.eventId] = pipe.GetShader(rd.ShaderStage.Mesh)
        if bundles:
            blockers.append('unresolved bundle executions')
        if bias_unknown:
            blockers.append('dynamic bias unresolved')
        if not variant:
            blockers.append('other pixel shader')
        elif variant == 'ps_quad':
            blockers.append('quad mask and late depth')
        elif manifest['modules'][variant].get('discard') is not False:
            blockers.append('pixel discard or missing disassembly')
        if not a.events or not a.events[-1].fileOffset or offsets[a.events[-1].fileOffset] != 1:
            blockers.append('possible counter alias')
        if manifest['status'] != 'ready':
            blockers.append('compiler ' + manifest['status'])
        shape = None
        pos = [p for p in ms.outputSignature if p.systemValue == rd.ShaderBuiltin.Position]
        try:
            require(len(pos) == 1 and pos[0].compCount == 4 and pos[0].varType == rd.VarType.Float,
                    'missing float4 position')
            require('amplification' not in blockers, 'amplification group mapping unavailable')
            groups = math.prod(a.dispatchDimension)
            require(0 < groups <= remaining, 'invalid dispatch or census budget exceeded')
            remaining -= groups
            shape = geometry.inspect(rd, c, a, direction)
            if not shape['fixed']:
                blockers.append('outside fixed group layout')
        except ValueError as exc:
            blockers.append(str(exc))
        if not blockers and read_outputs:
            # Repeat the event after the first-use bindless feedback pass.
            c.SetFrameEvent(a.eventId, True)
            targets[a.eventId] = target_hashes(rd, c, views)
        rows.append(dict(event=a.eventId, variant=variant, direction=direction,
                         indirect=bool(a.flags & rd.ActionFlags.Indirect), blockers=blockers,
                         geometry=shape))
    return dict(mesh_events=len(mesh), unidentified_mesh_events=unknown, rows=rows), sources, targets


def counters(rd, c, ids):
    kinds = (rd.GPUCounter.PSInvocations, rd.GPUCounter.SamplesPassed)
    require(all(k in c.EnumerateCounters() for k in kinds), 'counters unavailable')
    values = {i: {} for i in ids}
    results = c.FetchCounters(list(kinds))
    require(c.GetFatalErrorStatus() == rd.ResultCode.Succeeded, 'fatal counter replay error')
    for r in results:
        if r.eventId in values and int(r.counter) in map(int, kinds):
            k = 'ps' if int(r.counter) == int(kinds[0]) else 'samples'
            require(k not in values[r.eventId] and 0 <= r.value.u64 < (1 << 64)-1,
                    'duplicate or invalid counter')
            values[r.eventId][k] = r.value.u64
    require(all(len(v) == 2 for v in values.values()), 'missing event counters')
    return values


def compare(rd, c, report, sources, targets, codes, manifest):
    # RenderDoc replacement applies to every use. No substitution on a mixed cohort.
    rows = report['rows']
    if not rows or report['unidentified_mesh_events'] or any(r['blockers'] for r in rows):
        return {'status': 'incomplete or blocked cohort'}
    directions = {r['direction'] for r in rows}
    if len(directions) != 1 or len(set(sources.values())) != 1:
        return {'status': 'mixed depth or resource identity'}
    if not any(r['geometry']['counts']['swaps'] for r in rows):
        return {'status': 'no predicted swaps'}
    code = codes['ms_' + directions.pop()]
    source = next(iter(sources.values()))
    require(source != rd.ResourceId.Null(), 'missing replay shader')
    replacement, _ = c.BuildTargetShader('main', rd.ShaderEncoding.DXIL, code,
                                          rd.ShaderCompileFlags(), rd.ShaderStage.Mesh)
    require(replacement != rd.ResourceId.Null() and replacement != source, 'cannot build replay shader')
    try:
        def sample(changed):
            arm = {**codes, 'ms': code} if changed else codes
            stats = counters(rd, c, sources)
            observed, _, outputs = census(rd, c, manifest, arm, True)
            require(outputs == targets and observed['mesh_events'] == report['mesh_events'] and
                    not observed['unidentified_mesh_events'] and len(observed['rows']) == len(rows),
                    'output or event membership changed')
            for ref, actual in zip(rows, observed['rows']):
                require(all(actual[k] == ref[k] for k in ('event', 'variant', 'direction', 'blockers',
                                                          'indirect')), 'replay state changed')
                a, b = ref['geometry'], actual['geometry']
                require(a['layout'] == b['layout'] and a['vertices'] == b['vertices'] and
                        a['predicted' if changed else 'original'] == b['original'],
                        'replayed geometry differs from expected order')
            return stats

        first = sample(False)
        def replaced():
            # Force post-mesh re-extraction by invalidating RenderDoc's MeshOut
            # cache between B1 and B2. Removing the override also refreshes A2.
            try:
                c.ReplaceResource(source, replacement)
                return sample(True)
            finally:
                c.RemoveReplacement(source)
        changed = replaced()
        again = replaced()
        last = sample(False)
    finally:
        c.FreeTargetResource(replacement)
    runs = [first, changed, again, last]
    if first != last or changed != again:
        return dict(status='unstable counters', runs=runs)
    if (any(not any(v['ps'] for v in run.values()) for run in runs) or
            any(v['ps'] == 0 and v['samples'] > 0 for run in runs for v in run.values())):
        return dict(status='unconfirmed pixel counter', runs=runs)
    def delta(k):
        return sum(first[e][k] - changed[e][k] for e in sources)
    total = sum(v['ps'] for v in first.values())
    events = [dict(event=e, original_ps=first[e]['ps'], candidate_ps=changed[e]['ps'],
                   ps_invocations_saved=first[e]['ps']-changed[e]['ps'],
                   passed_samples_delta=first[e]['samples']-changed[e]['samples'])
              for e in sources]
    return dict(status='stable replay', runs=runs, events=events, original_ps_invocations=total,
                candidate_ps_invocations=total-delta('ps'), ps_invocations_saved=delta('ps'),
                passed_samples_delta=delta('samples'))


def baseline(rd, c, rows):
    ids = [r['event'] for r in rows if 'possible counter alias' not in r['blockers']]
    if not ids:
        return dict(status='no unambiguous matches')
    first, second = counters(rd, c, ids), counters(rd, c, ids)
    if first != second:
        return dict(status='unstable counters', runs=[first, second])
    if not any(x['ps'] for x in first.values()) or any(
            x['samples'] and not x['ps'] for x in first.values()):
        return dict(status='unconfirmed pixel counter', runs=[first, second])
    # Attribute the whole event once, even if several groups would swap.
    # This is work observed in those events, never a savings estimate.
    candidates = [r for r in rows if not r['blockers']]
    def included(field):
        return sum(first[r['event']]['ps'] for r in candidates if r['geometry']['counts'][field])
    return dict(status='repeatable baseline', events=first, counted_events=len(ids),
                excluded_events=len(rows)-len(ids),
                ps_in_events_with_swaps=included('swaps'),
                ps_in_events_with_box_overlap=included('overlapping_boxes'),
                ps_invocations=sum(v['ps'] for v in first.values()))


def measure(rd, c, manifest, codes, compare_requested=False, count_requested=False):
    api = c.GetAPIProperties()
    require(api.pipelineType == api.localRenderer == rd.GraphicsAPI.D3D12, 'D3D12 capture required')
    if compare_requested or count_requested:
        require(api.vendor not in (rd.GPUVendor.Software, rd.GPUVendor.Unknown) and not api.degraded,
                'hardware replay required for counters')
    report, sources, targets = census(rd, c, manifest, codes, compare_requested)
    rows = [r for r in report['rows'] if r['variant']]
    report.update(pair=manifest['pair'], compiler=manifest['status'], matched_events=len(rows),
                  profile=manifest.get('profile'), compiler_reason=manifest.get('reason'),
                  vendor=str(api.vendor), shader_sha256={k: sha(v) for k, v in codes.items()},
                  blockers=dict(Counter(reason for r in rows for reason in set(r['blockers']))),
                  geometry_only_with_swaps=sum(bool(r['geometry'] and
                                                    r['geometry']['counts']['swaps']) for r in rows),
                  geometry_observed=sum(r['geometry'] is not None for r in rows),
                  state_and_shape_candidates=sum(not r['blockers'] for r in rows),
                  candidates_with_swaps=sum(not r['blockers'] and r['geometry']['counts']['swaps'] > 0
                                            for r in rows),
                  candidates_with_box_overlap=sum(not r['blockers'] and
                                                  r['geometry']['counts']['overlapping_boxes'] > 0
                                                  for r in rows))
    if count_requested:
        report['baseline'] = baseline(rd, c, rows)
    if compare_requested:
        report['comparison'] = compare(rd, c, report, sources, targets, codes, manifest)
    require(c.GetFatalErrorStatus() == rd.ResultCode.Succeeded, 'fatal replay error')
    return report
