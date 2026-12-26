"""Offline controls, using DXC and DXV with synthetic modules only."""
import hashlib
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import bundle
sys.path.insert(0, str(Path(bundle.__file__).parent / 'replay'))
import meter


class BundleTest(unittest.TestCase):
    def setUp(self):
        sandbox = tempfile.TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.root = Path(sandbox.name)
        self.raw = self.root / 'raw'
        self.raw.mkdir()
        self.dest = self.root / 'signed'
        for pair in bundle.PAIRS:
            self.status(pair, 'missing', 'mesh record')

    def status(self, pair, status, reason):
        (self.raw / f'{pair}.status').write_text(
            '\t'.join((*bundle.PAIRS[pair], status, reason)))

    def program(self, tag, value):
        stage = tag[:2]
        path = self.raw / f'trees-{tag}.dxil'
        hlsl = self.root / 'program.hlsl'
        hlsl.write_text(f'float4 main() : SV_Target {{ return {value}; }}' if stage == 'ps'
                        else '''
            struct V { float4 pos : SV_Position; };
            [numthreads(1,1,1)] [outputtopology("triangle")]
            void main(out vertices V v[3], out indices uint3 i[1]) {
                SetMeshOutputCounts(3, 1);
                v[0].pos = float4(0, 0, Z, 1);
                v[1].pos = float4(1, 0, Z, 1);
                v[2].pos = float4(0, 1, Z, 1);
                i[0] = uint3(0, 1, 2);
            }
        '''.replace('Z', str(value)))
        sp.run(['dxc', '-T', stage + '_6_6', '-Fo', path, hlsl], check=True)
        return path.read_bytes()

    def test_explicit_opt_in(self):
        script = Path(bundle.__file__)
        proc = sp.run([sys.executable, '-B', script, self.dest, '--cache', self.raw / 'trees.status'],
                      capture_output=True)
        self.assertEqual(proc.returncode, 2)
        self.assertIn(b'--private-local-only', proc.stderr)
        self.assertFalse(self.dest.exists())

    def test_pair_and_absent_control(self):
        self.status('trees', 'ready', '')
        inputs = {tag: self.program(tag, n / 8)
                  for n, tag in enumerate(('ms', 'ms_lt', 'ms_gt', 'ps', 'ps_quad'))}
        bundle.package(self.raw, self.dest)
        manifest = json.loads((self.dest / 'trees.json').read_text())
        self.assertEqual(set(inputs), set(manifest['modules']))
        self.assertFalse(manifest['modules']['ps']['discard'])
        for tag, record in manifest['modules'].items():
            signed = (self.dest / record['file']).read_bytes()
            self.assertEqual(hashlib.sha256(signed).hexdigest(), record['sha256'])
            self.assertNotEqual(signed[4:20], bytes(16))
            raw = inputs[tag]
            expected = raw[:4] + bytes(16) + raw[20:]
            self.assertEqual(expected, bundle.zero_digest(signed))
            self.assertEqual(hashlib.sha256(expected).hexdigest(), record['sha256_zero_digest'])
        missing = json.loads((self.dest / 'water.json').read_text())
        self.assertEqual((missing['status'], missing['modules']), ('missing', {}))

    def test_meter_requires_signed_bundle_identities(self):
        self.status('trees', 'ready', '')
        for i, tag in enumerate(('ms', 'ms_lt', 'ms_gt', 'ps')):
            self.program(tag, i / 8)
        bundle.package(self.raw, self.dest)
        manifest = self.dest / 'trees.json'
        row, codes = meter.load_bundle(manifest)
        self.assertEqual(row['status'], 'ready')
        self.assertEqual(set(codes), {'ms', 'ms_lt', 'ms_gt', 'ps'})
        path = self.dest / row['modules']['ms_lt']['file']
        damaged = bytearray(path.read_bytes())
        damaged[4] ^= 1
        path.write_bytes(damaged)
        with self.assertRaisesRegex(ValueError, 'digest mismatch'):
            meter.load_bundle(manifest)

    def test_rejected_retains_originals(self):
        self.status('trees', 'rejected', 'signature')
        self.program('ms', 0.5)
        self.program('ps', 0.5)
        bundle.package(self.raw, self.dest)
        row = json.loads((self.dest / 'trees.json').read_text())
        self.assertEqual(set(row['modules']), {'ms', 'ps'})

    def test_refuse_ambiguous_candidates(self):
        self.status('trees', 'ready', '')
        for tag in ('ms', 'ms_lt', 'ms_gt', 'ps'):
            self.program(tag, 0.5)
        with self.assertRaisesRegex(ValueError, 'indistinct'):
            bundle.package(self.raw, self.dest)

    def test_discard_is_visible_in_signed_pixel_disassembly(self):
        self.status('trees', 'rejected', 'signature')
        self.program('ms', 0.5)
        hlsl = self.root / 'clip.hlsl'
        hlsl.write_text('float4 main(float4 p : SV_Position) : SV_Target { clip(p.x-4); return 1; }')
        sp.run(['dxc', '-T', 'ps_6_6', '-Fo', self.raw/'trees-ps.dxil', hlsl], check=True)
        bundle.package(self.raw, self.dest)
        manifest = json.loads((self.dest/'trees.json').read_text())
        self.assertTrue(manifest['modules']['ps']['discard'])

    def test_refuse_truncated_input(self):
        (self.raw / 'trees-ms.dxil').write_bytes(self.program('ms', 0.5)[:-1])
        with self.assertRaisesRegex(ValueError, 'DXBC'):
            bundle.package(self.raw, self.dest)


if __name__ == '__main__':
    unittest.main()
