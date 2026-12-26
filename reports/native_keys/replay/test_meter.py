"""Duck-typed API controls. Counter values are deliberately invented test inputs."""
from pathlib import Path
from types import SimpleNamespace as Obj
import json
import struct
import os
import sys
import tempfile
import unittest
from unittest.mock import patch

import meter
import replay

RD = Obj(GPUVendor=Obj(Software=10, Unknown=0), ResultCode=Obj(Succeeded=0),
         ResourceId=Obj(Null=lambda: 0), ActionFlags=Obj(MeshDispatch=1, Indirect=2),
         CompareFunction=Obj(Less=1, Greater=2), FillMode=Obj(Solid=1),
         ConservativeRaster=Obj(Disabled=0), ResourceFormatType=Obj(Regular=1),
         CompType=Obj(Depth=1), ShaderBuiltin=Obj(ColorOutput=2, Position=1, IsFrontFace=3),
         ShaderStage=Obj(Mesh=1, Pixel=2), VarType=Obj(Float=1), MeshDataStage=Obj(MeshOut=1),
         Topology=Obj(TriangleList=1), GraphicsAPI=Obj(D3D12=1), ShaderEncoding=Obj(DXIL=1),
         Subresource=Obj, ShaderCompileFlags=Obj, GPUCounter=Obj(PSInvocations=11, SamplesPassed=12))


def container(k):
    return b'DXBC' + bytes(20) + struct.pack('<II', 32, k)


CODES = {k: container(i) for i, k in enumerate(('ms', 'ms_lt', 'ms_gt', 'ps', 'ps_quad'))}
READY = dict(status='ready', pair='trees', modules={'ps': {'discard': False}})


def triangle_pair():
    points = [(-.5, -.5, .5, 1.), (.5, -.5, .5, 1.), (-.5, .5, .5, 1.)]
    points += [(x, y, .25, w) for x, y, _, w in points]
    return (points + [(0., 0., 0., 1.)]*26, [(0, 1, 2), (3, 4, 5)] + [(0, 0, 0)]*30)


class Controller:
    def __init__(self):
        self.events = [Obj(eventId=42, flags=3, dispatchDimension=(2, 1, 1), children=[],
                           events=[Obj(fileOffset=490)])]
        self.changed = self.freed = False
        self.mode = ''
        self.calls = 0
        self.material = 'ps'
        self.ds = Obj(depthEnable=True, depthWrites=True, depthFunction=1,
                      depthBoundsEnable=False, stencilEnable=False)
        self.raster = Obj(fillMode=1, depthClip=True, depthBias=0, slopeScaledDepthBias=0,
                          forcedSampleCount=0, conservativeRasterization=0, shadingRateImage=0,
                          baseShadingRate=(1, 1))
        self.blend = Obj(enabled=False, logicOperationEnabled=False, writeMask=15)
        self.arm = 'ms_lt'
        self.before = triangle_pair()
        vertices, triangles = self.before
        self.after = vertices, triangles[1::-1]+triangles[2:]

    def GetRootActions(self):
        return [Obj(children=self.events)]

    def GetAPIProperties(self):
        return Obj(pipelineType=1, localRenderer=1, vendor=10 if self.mode == 'software' else 2, degraded=False)

    def GetFatalErrorStatus(self):
        return int(self.mode == 'fatal')

    def GetStructuredFile(self):
        name = {'dynamic': 'RSSetDepthBias', 'bundle': 'ExecuteBundle'}.get(self.mode, 'DispatchMesh')
        return Obj(chunks=[Obj(name=name)])

    def GetTextures(self):
        return [Obj(resourceId=i, msSamp=1, depth=1) for i in [3, 4]]

    def SetFrameEvent(self, eid, force):
        self.current = eid

    def GetPipelineState(self):
        return self

    def GetShader(self, stage):
        return 2 if self.changed else 1

    def GetShaderReflection(self, stage):
        if stage == 2:
            return Obj(rawBytes=CODES[self.material], readWriteResources=[], inputSignature=[],
                       outputSignature=[Obj(systemValue=2, semanticIndex=0)])
        src = CODES[self.arm] if self.changed and self.mode != 'unchanged' else CODES['ms']
        return Obj(rawBytes=src, readWriteResources=[],
                   outputSignature=[Obj(systemValue=1, compCount=4, varType=1)])

    def GetD3D12PipelineState(self):
        fmt = Obj(type=1, compType=1, compByteWidth=4, compCount=1)
        def view(i):
            return Obj(resource=i, firstMip=0, firstSlice=0, numSlices=1, format=fmt)
        return Obj(ampShader=Obj(resourceId=0),
                   outputMerger=Obj(depthStencilState=self.ds, depthReadOnly=False, depthTarget=view(3),
                                    blendState=Obj(alphaToCoverage=False, independentBlend=True, blends=[self.blend]),
                                    renderTargets=[view(4)]),
                   rasterizer=Obj(viewports=[Obj(minDepth=0, maxDepth=1)], sampleMask=1, state=self.raster))

    def GetPostVSData(self, *args):
        return Obj(status='', dispatchSize=(1, 2, 1) if self.mode == 'reshaped' else (2, 1, 1),
                   topology=1, unproject=True, baseVertex=0, indexByteStride=4,
                   meshletOffset=0, meshletIndexOffset=0, vertexByteStride=16, perPrimitiveStride=0,
                   vertexResourceId=8, indexResourceId=8, vertexByteOffset=32, indexByteOffset=1056,
                   meshletSizes=[Obj(numVertices=32, numIndices=96)]*2, numIndices=192)

    def GetBufferData(self, resource, offset, length):
        points, triangles = self.after if self.changed else self.before
        if self.changed and self.mode == 'silent':
            triangles = self.before[1]
        if offset == 32:
            return b''.join(struct.pack('<4f', *v) for v in points)*2
        if self.mode == 'short':
            return b''
        return b''.join(struct.pack('<I', i + base) for base in [0, 32 if self.mode != 'rebase' else 0]
                        for tri in triangles for i in tri)

    def GetTextureData(self, rid, sub):
        return bytes([rid, int(self.changed and self.mode == 'output' and rid == 3)])

    def EnumerateCounters(self):
        return [11, 12]

    def FetchCounters(self, kinds):
        self.calls += 1
        ps = 75 if self.changed else 100
        if self.changed:
            ps = {'unstable': self.calls + 75, 'flat': 100, 'regression': 105}.get(self.mode, ps)
        return [Obj(eventId=42, counter=k, value=Obj(u64=v)) for k, v in
                [(11, ps), (12, 16 if self.changed else 20)] if self.mode != 'missing' or k == 12]

    def BuildTargetShader(self, entry, encoding, data, flags, stage):
        if data != CODES[self.arm]:
            raise ValueError('wrong depth direction')
        return 2, ''

    def ReplaceResource(self, original, new):
        self.changed = True

    def RemoveReplacement(self, original):
        self.changed = False

    def FreeTargetResource(self, resource):
        self.freed = True


class ReplayTests(unittest.TestCase):
    def test_controller_census_is_read_only(self):
        c = Controller()
        result = meter.measure(RD, c, READY, CODES)
        self.assertEqual((result['mesh_events'], result['candidates_with_box_overlap']), (1, 1))
        item = result['rows'][0]
        self.assertTrue(item['indirect'])
        stats = item['geometry']['counts']
        self.assertEqual([stats[k] for k in ('groups', 'pairs', 'swaps', 'repeated')], [2, 32, 2, 30])
        self.assertEqual(c.calls, 0)
        self.assertFalse(c.changed or c.freed)

    def test_covered_samples_cannot_establish_shading(self):
        for mode, expected in [('', 25), ('flat', 0), ('regression', -5), ('unstable', None)]:
            c = Controller()
            c.mode = mode
            result = meter.measure(RD, c, READY, CODES, True)['comparison']
            self.assertEqual(result.get('ps_invocations_saved'), expected)
            if expected is not None:
                self.assertEqual(result['events'][0]['ps_invocations_saved'], expected)
                self.assertEqual(result['events'][0]['event'], 42)
                self.assertEqual(result['events'][0]['passed_samples_delta'], 4)
            self.assertEqual(c.calls, 4)
            self.assertTrue(c.freed and not c.changed)

    def test_counts_still_available_after_static_refusal(self):
        c = Controller()
        report = meter.measure(RD, c, dict(READY, status='rejected'), CODES, count_requested=True)
        self.assertEqual(report['geometry_only_with_swaps'], 1)
        self.assertEqual(report['state_and_shape_candidates'], 0)
        self.assertEqual(report['baseline']['ps_invocations'], 100)
        self.assertEqual(report['baseline']['ps_in_events_with_swaps'], 0)
        counted = meter.measure(RD, c, READY, CODES, count_requested=True)['baseline']
        self.assertEqual(counted['ps_in_events_with_box_overlap'], 100)
        self.assertEqual(counted['ps_in_events_with_swaps'], 100)
        self.assertFalse(c.changed or c.freed)
        for c.mode in ('fatal', 'software'):
            with self.assertRaises(ValueError):
                meter.measure(RD, c, READY, CODES, count_requested=True)

    def test_reverse_and_variant(self):
        c = Controller()
        c.before, c.after = c.after, c.before
        c.ds.depthFunction = 2
        c.arm = 'ms_gt'
        result = meter.measure(RD, c, READY, CODES, True)
        self.assertEqual(result['comparison']['status'], 'stable replay')
        c.material = 'ps_quad'
        result = meter.measure(RD, c, READY, CODES, True)
        self.assertEqual(result['rows'][0]['variant'], 'ps_quad')
        self.assertIn('quad mask and late depth', result['blockers'])
        self.assertEqual(result['state_and_shape_candidates'], 0)
        c.material = 'ps'
        for flags in ({'discard': True}, {}):
            meta = dict(READY, modules={'ps': flags})
            result = meter.measure(RD, c, meta, CODES, True)
            self.assertIn('pixel discard or missing disassembly', result['blockers'])
        self.assertEqual(c.calls, 4)

    def test_bad_geometry_or_state_blocks_replacement(self):
        for mode in ('short', 'rebase', 'blend', 'stencil', 'bias', 'reshaped', 'mask', 'dynamic', 'bundle', 'aliases', 'unrelated', 'rejected'):
            c = Controller()
            c.mode = mode
            c.blend.enabled = mode == 'blend'
            c.blend.writeMask = int(mode != 'mask')
            c.raster.depthBias = int(mode == 'bias')
            c.ds.stencilEnable = mode == 'stencil'
            if mode == 'aliases':
                c.events.append(Obj(**{**vars(c.events[0]), 'eventId': 99}))
            if mode == 'unrelated':
                c.material = 'ms'
            manifest = dict(READY, status='rejected') if mode == 'rejected' else READY
            report = meter.measure(RD, c, manifest, CODES, True)
            self.assertEqual(report['state_and_shape_candidates'], 0, mode)
            self.assertEqual(c.calls, 0)

    def test_limit_is_cumulative_and_fatal_counters_stop_early(self):
        c = Controller()
        c.events.append(Obj(**{**vars(c.events[0]), 'eventId': 99, 'events': [Obj(fileOffset=600)]}))
        with patch.object(meter, 'MAX_GROUPS', 3):
            report = meter.measure(RD, c, READY, CODES, True)
        self.assertEqual((report['geometry_observed'], report['state_and_shape_candidates']), (1, 1))
        self.assertIn('invalid dispatch or census budget exceeded', report['rows'][1]['blockers'])
        self.assertEqual(c.calls, 0)
        c.mode = 'fatal'
        with self.assertRaisesRegex(ValueError, 'fatal counter replay'):
            meter.measure(RD, c, READY, CODES, count_requested=True)
        self.assertEqual(c.calls, 1)

    def test_failures_restore_replay(self):
        for mode in ('output', 'missing', 'silent', 'unchanged'):
            c = Controller()
            c.mode = mode
            with self.assertRaises(ValueError):
                meter.measure(RD, c, READY, CODES, True)
            self.assertTrue(c.freed and not c.changed)

    def test_worker_stops_on_replay_error(self):
        with tempfile.TemporaryDirectory() as d:
            result = Path(d)/'result.json'
            job = json.dumps(dict(result=str(result)))
            with (patch.dict(os.environ, {replay.JOB: job}),
                  patch.dict(sys.modules, renderdoc=RD),
                  patch.object(replay, 'run_controller', side_effect=ValueError('bad replay'))):
                with self.assertRaises(SystemExit):
                    replay.worker()
                self.assertIn('bad replay', json.loads(result.read_text())['error'])
                with self.assertRaises(SystemExit) as exc:
                    replay.worker()
                self.assertEqual(exc.exception.code, 1)

    def test_city_label_is_bound_to_capture(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d)/'label.json'
            for sha, dist in [('a', 600), ('a', 1200), ('b', 601)]:
                p.write_text(json.dumps(dict(submission_frame=9, route_m=dist, capture_sha256=sha)))
                if sha == 'a' and dist < 1200:
                    self.assertEqual(replay.label(p, 'a')['submission_frame'], 9)
                else:
                    with self.assertRaises(ValueError):
                        replay.label(p, 'a')
            self.assertIsNone(replay.label(None, 'a'))


if __name__ == '__main__':
    unittest.main()
