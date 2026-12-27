"""Controller doubles. No captured shaders, game data or hardware measurements."""
import hashlib
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace as O
import unittest
from unittest.mock import patch

import budget
import census
import replay

RD = O(GraphicsAPI=O(D3D12=1), GPUVendor=O(Software=10, Unknown=0), ResultCode=O(Succeeded=0),
       ResourceId=O(Null=lambda: 0), ActionFlags=O(MeshDispatch=1), ShaderStage=O(Mesh=1, Pixel=2),
       ShaderStageMask=O(Pixel=16), CompareFunction=O(Less=1, Greater=2),
       FillMode=O(Solid=1), ShadingRateCombiner=O(Keep=0), ConservativeRaster=O(Disabled=0), ResourceFormatType=O(Regular=1),
       CompType=O(Depth=1), ShaderBuiltin=O(ColorOutput=2),
       GPUCounter=O(PSInvocations=11, SamplesPassed=12, EventGPUDuration=13))


class Controller:
    def __init__(self):
        self.api = O(pipelineType=1, localRenderer=1, vendor=2, degraded=False)
        self.events = [O(eventId=i*10, events=[O(fileOffset=600*i)], children=[], flags=1)
                       for i in (1, 2, 3)]
        self.depth = O(depthEnable=True, depthWrites=True, depthFunction=2, depthBoundsEnable=False,
                       stencilEnable=False)
        self.raster = O(fillMode=1, depthClip=True, depthBias=0, slopeScaledDepthBias=0,
                        forcedSampleCount=0, conservativeRasterization=0, shadingRateImage=0,
                        baseShadingRate=(1, 1), shadingRateCombiners=(0, 0))
        self.blend = O(enabled=False, logicOperationEnabled=False, writeMask=15)
        self.params = [O(reg=0, space=0, visibility=v, constants=b'\0'*20 + bytes([bits, 0, 0, 0]))
                       for v, bits in [(1, 10), (16, 5)]]
        self.mode = ''
        self.fetches = 0

    def GetRootActions(self):
        return [O(children=self.events)]

    def GetAPIProperties(self):
        return self.api

    def GetFatalErrorStatus(self):
        return int(self.mode == 'fatal')

    def GetStructuredFile(self):
        return O(chunks=[O(name=self.mode)])

    def SetFrameEvent(self, eid, force):
        self.current = eid

    def GetPipelineState(self):
        return self

    def GetTextures(self):
        return [O(resourceId=i, width=1920, height=1080, arraysize=1, mips=1, depth=1,
                  msSamp=4 if self.mode == 'msaa' else 1) for i in (1, 2)]

    def GetShaderReflection(self, stage):
        identity = 3 if stage == 2 and self.current == 30 else stage
        code = b'DXBC' + bytes(20) + (32).to_bytes(4, 'little') + bytes(3) + bytes([identity])
        return O(rawBytes=code, readWriteResources=[], outputSignature=[O(systemValue=2, semanticIndex=0)])

    def GetD3D12PipelineState(self):
        def target(i):
            return O(resource=i, firstMip=0, firstSlice=0, numSlices=1,
                     format=O(type=1, compType=1, compByteWidth=4, compCount=1))
        return O(rootSignature=O(parameters=self.params), ampShader=O(resourceId=0),
                 pipelineResourceId=8, predication=O(resourceId=int(self.mode == 'predicated')), outputMerger=O(depthStencilState=self.depth,
                 depthReadOnly=False, depthTarget=target(1), renderTargets=[target(2)],
                 blendState=O(alphaToCoverage=False, independentBlend=True, blends=[self.blend])),
                 rasterizer=O(viewports=[O(minDepth=0, maxDepth=1)], sampleMask=0xffffffff,
                              state=self.raster))

    def EnumerateCounters(self):
        return [11, 12, 13]

    def FetchCounters(self, counters):
        self.fetches += 1
        for eid in (10, 20, 30):
            for k in counters:
                if self.mode == 'missing' and eid == 20 and k == 12:
                    continue
                count = (10 if k == 11 else 7)*eid
                if self.mode == 'drift' and eid == 10:
                    count += self.fetches
                if self.mode == 'zeros':
                    count = 0
                seconds = (eid+self.fetches)*1e-6
                if self.mode == 'nan':
                    seconds = float('nan')
                yield O(eventId=eid, counter=k, value=O(u64=count, d=seconds))
                if self.mode == 'duplicate':
                    yield O(eventId=eid, counter=k, value=O(u64=count, d=seconds))


def measure(c, count=True, decoder=None):
    if decoder is None:
        def decoder(data):
            if data[-1] == 3:
                raise ValueError('ordinary')
            return 5, []
    with patch.object(census, 'inspect', decoder):
        output = census.measure(RD, c, lambda raw: raw, count)
    return dict(schema='quad-census-v1', capture_sha256='1'*64, route=None, **output)


def attest(ids):
    group = dict(events=ids, proofs=dict.fromkeys(budget.GATES, True))
    return dict(capture_sha256='1'*64, epochs=[group])


PRICE = dict(kind='assumption', width=1920, height=1080, roundtrip_ns=8000, state_ns=1000)


class Tests(unittest.TestCase):
    def test_baseline_and_setup_scenarios(self):
        data = measure(Controller())
        out = budget.summarize(data, attest([10, 20]), PRICE)
        self.assertIsNone(out['route'])
        self.assertEqual(out['mesh']['ps'], 600)
        self.assertEqual(out['partial']['ps'], 300)
        self.assertEqual(out['screened']['passed'], 210)
        self.assertEqual(out['reviewed']['event_sums_ns'], [32000, 34000])
        self.assertEqual(data['rows'][0]['mask'], 5)
        epoch, = out['epochs']
        self.assertEqual(epoch['bridge_payload_bytes'], 35251200)
        self.assertEqual(epoch['per_draw_payload_bytes'], 70502400)
        self.assertEqual(epoch['one_bridge']['required_fraction'], [9000/32000, 9000/34000])
        self.assertEqual(epoch['per_draw']['assumed_total_ns'], 18000)
        data['rows'][1]['pso'] = 'another'
        self.assertEqual(budget.summarize(data, attest([10, 20]), PRICE)['epochs'][0]['state_sets'], 2)

    def test_no_review_or_counters(self):
        c = Controller()
        out = budget.summarize(measure(c, False))
        self.assertEqual(c.fetches, 0)
        self.assertEqual(out['screened']['events'], 2)
        self.assertIsNone(out['reviewed'])
        self.assertIsNone(out['mesh']['ps'])
        with self.assertRaises(ValueError):
            budget.summarize(measure(c, False), attest([10]))

    def test_unknowns_and_drift_do_not_count(self):
        for mode, expected in [('missing', 100), ('drift', 200), ('zeros', None)]:
            c = Controller()
            c.mode = mode
            result = measure(c)
            self.assertEqual(budget.summarize(result)['partial']['ps'], expected)
            with self.assertRaises(ValueError):
                budget.summarize(result, attest([10, 20]))

    def test_alias_across_nonmesh_commands(self):
        c = Controller()
        c.events[2].flags = 0
        c.events[2].events[0].fileOffset = 600
        data = measure(c)
        self.assertEqual(budget.summarize(data)['partial']['ps'], 200)
        with self.assertRaises(ValueError):
            budget.summarize(data, attest([10]))

    def test_counter_and_device_failures(self):
        for mode in ('nan', 'duplicate', 'fatal'):
            c = Controller()
            c.mode = mode
            with self.assertRaises(ValueError):
                measure(c)
        c = Controller()
        c.api.vendor = 10
        with self.assertRaises(ValueError):
            measure(c)

    def test_dynamic_depth_bias_requires_separate_proof(self):
        c = Controller()
        c.mode = 'RSSetDepthBias'
        report = measure(c)
        r = attest([10])
        with self.assertRaisesRegex(ValueError, 'unresolved'):
            budget.summarize(report, r)
        r['epochs'][0]['proofs']['dynamic_bias_absent'] = True
        self.assertEqual(budget.summarize(report, r)['reviewed']['ps'], 100)

    def test_blocked_variants(self):
        for mode in ('vrs', 'msaa', 'ExecuteBundle', 'predicated', 'state', 'blend', 'stencil', 'root'):
            c = Controller()
            c.mode = mode
            c.depth.depthWrites = mode != 'state'
            c.depth.stencilEnable = mode == 'stencil'
            c.blend.enabled = mode == 'blend'
            if mode == 'vrs':
                c.raster.shadingRateCombiners = (1, 0)
            if mode == 'root':
                c.params.append(c.params[1])
            data = measure(c)
            self.assertEqual(budget.summarize(data)['screened']['events'], 0)
            with self.assertRaises(ValueError):
                budget.summarize(data, attest([20]))

    def test_review_and_cost_cannot_silently_change_scope(self):
        data = measure(Controller())
        for ids in ([10, 10], [20, 10], [30], [40], []):
            with self.assertRaises(ValueError):
                budget.summarize(data, attest(ids))
        for bad in (dict(width=320), dict(roundtrip_ns=True), dict(kind='llvmpipe-setup-v1')):
            with self.assertRaises(ValueError):
                budget.summarize(data, attest([10]), {**PRICE, **bad})
        r = attest([10])
        r['epochs'][0]['proofs']['query_and_predicate_free'] = False
        with self.assertRaises(ValueError):
            budget.summarize(data, r)
        for key, bad in [('ordinal', 12), ('depth', 'new')]:
            data = measure(Controller())
            data['rows'][1][key] = bad
            with self.assertRaises(ValueError):
                budget.summarize(data, attest([10, 20]))

    def test_labels_and_receipt(self):
        with tempfile.TemporaryDirectory() as tmp:
            path, review = Path(tmp)/'survey', Path(tmp)/'review'
            path.write_text(json.dumps(measure(Controller())))
            review.write_text(json.dumps(dict(report_sha256=hashlib.sha256(path.read_bytes()).hexdigest(),
                                              **attest([10]))))
            self.assertEqual(budget.evaluate(path, review)['reviewed']['ps'], 100)
            path.write_bytes(path.read_bytes()+b'\n')
            with self.assertRaises(ValueError):
                budget.evaluate(path, review)
            for x, city in ((599, False), (600, True), (1199, True), (1200, False)):
                review.write_text(json.dumps(dict(capture_sha256='2'*64, submission_frame=4, route_m=x)))
                self.assertEqual(replay.label(review, '2'*64)['city'], city)
                with self.assertRaises(ValueError):
                    replay.label(review, '3'*64)

    def test_matched_epoch_times_and_parity_veto(self):
        with tempfile.TemporaryDirectory() as tmp:
            data, review, spans = [Path(tmp)/s for s in ('data', 'review', 'spans')]
            data.write_text(json.dumps(measure(Controller())))
            report_hash = replay.digest(data)
            review.write_text(json.dumps(dict(report_sha256=report_hash, **attest([10, 20]))))
            runs = [dict(arm=c, complete_span=True, variant_bound=True,
                         parity_sha256='a'*64, context_sha256='b'*64,
                         relative_ns=[0, 1, 2, 102, 103] if c == 'A' else [0, 9, 18, 98, 120])
                    for c in 'ABBAABBA']
            record = dict(report_sha256=report_hash, review_sha256=replay.digest(review),
                          kind='private-quad-timestamps-v1', epochs=[dict(events=[10, 20], runs=runs)])

            def read():
                spans.write_text(json.dumps(record))
                out = budget.evaluate(data, review, timings_path=spans)
                return out['external_measurements'][0]

            self.assertFalse(read()['positive_in_both'])
            self.assertEqual(read()['blocks'][0]['net_saved_ns'], -17)
            for k, bad in [('context_sha256', '3'*64), ('parity_sha256', '1'*64),
                           ('arm', 'A'), ('complete_span', False), ('variant_bound', False)]:
                old = runs[1][k]
                runs[1][k] = bad
                with self.assertRaises(ValueError):
                    read()
                runs[1][k] = old
            record['epochs'][0]['events'] = [10]
            with self.assertRaises(ValueError):
                read()

    def test_every_stencil_key(self):
        keys = set()
        for bits in range(1, 15):
            compare, field, ref = census.stencil(bits)
            keys.add((compare, field))
            actual = sum(1 << i for i, t in enumerate([0, 5, 6, 3])
                         if ((t & field) == ref) == (compare == 'equal'))
            self.assertEqual(bits, actual)
        self.assertEqual(len(keys), 5)


if __name__ == '__main__':
    unittest.main()
