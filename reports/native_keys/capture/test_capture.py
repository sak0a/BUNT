"""Run the stock recorder's metadata path using a minimal synthetic host."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import export
from export import WATCH

HERE = Path(__file__).resolve().parent
STOCK = HERE.parents[2] / 'crates/jaxe-gpu/src/passrec.rs'


def build(directory):
    src = STOCK.read_bytes().replace(b'\r\n', b'\n')
    if hashlib.sha256(src).hexdigest() != 'a62e8112482a2099fcaf00d76a72da427984cd374442e9e61d31a0e6d2fb48d5':
        raise ValueError('check stock pass recorder source before extracting functions')
    # Metadata path only. Keep configuration, watch filter, pending list handling,
    # constant cap, submission processing and index serializer exactly as written.
    ranges = [(52,67), (69,408), (614,620), (649,859), (1093,1136),
              (1176,1260), (1816,1966)]
    lines = src.splitlines(keepends=True)
    (directory/'writer.rs').write_bytes(b'\n'.join(b''.join(lines[a-1:b]) for a,b in ranges))
    binary = directory/'producer'
    env = dict(os.environ, OUT_DIR=str(directory), TMPDIR=str(directory))
    subprocess.run(['rustc','--edition=2024',HERE/'producer.rs','-o',binary],env=env,check=True)
    return binary


def emit(binary, first=4294967295, **overrides):
    env = {k:v for k,v in os.environ.items() if not k.startswith('JAXE_')}
    env.update(JAXE_RECORD=WATCH,JAXE_RECORD_FIRST=str(first),JAXE_RECORD_CONSTANTS='0')
    env.update(overrides)
    return subprocess.check_output([binary],env=env,stderr=subprocess.PIPE)


class Capture(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.folder.cleanup)
        cls.root = Path(cls.folder.name)
        cls.binary = build(cls.root)
        cls.raw = emit(cls.binary)
        cls.index = cls.root / 'index.txt'
        cls.index.write_bytes(cls.raw)

    def test_order_and_identity(self):
        result = export.collect(self.index)
        self.assertEqual(result['schema'], 'mesh-commands-v1')
        rows = result['commands']
        self.assertEqual([r['exec_id'] for r in rows], [4,5,2,3,7])
        self.assertEqual([r['pair'] for r in rows], ['water','water_alternate']+['trees']*3)
        self.assertEqual([r['groups_x'] for r in rows], [None,3,5,0,6])
        self.assertEqual((rows[0]['max_records'], rows[0]['stride_bytes']), (7,12))
        # Clear takes position zero on list 31. Repeated submission 74 drains
        # nothing from list 31 but still advances the recorder's list index.
        self.assertEqual([(r['submission'],r['list_in_submission'],r['list_id'],r['pos'])
                          for r in rows], [(71,1,32,0),(71,1,32,1),(73,0,31,1),(73,0,31,2),(74,1,45,0)])
        self.assertEqual(result['selected']['targets']['trees']['direct_groups_requested'],11)
        self.assertIsNone(result['selected']['city_membership'])
        self.assertIsNone(result['actual_pipeline_variant'])
        self.assertIsNone(result['completed_draws'])

    def test_bound_selection(self):
        sha = hashlib.sha256(self.raw).hexdigest()
        result = export.collect(self.index, (17,17), sha)
        self.assertEqual([r['recording_frame'] for r in result['commands']], [16,16,17])
        for span, digest in [((17,17), None), ((17,17),'0'*64), ((17,18),sha)]:
            with self.assertRaises(ValueError):
                export.collect(self.index, span, digest)

    def test_cap_is_additive_but_loses_identities(self):
        p = self.root/'limited.txt'
        p.write_bytes(emit(self.binary,1))
        summary = export.reach.read(p)
        self.assertEqual(summary['targets']['trees']['count_only_records'],1)
        self.assertEqual(summary['targets']['water_alternate']['count_only_records'],1)
        with self.assertRaisesRegex(ValueError,'count-only'):
            export.collect(p)

    def test_payload_capture_disabled(self):
        for change in ({'JAXE_RECORD_CONSTANTS':'1'}, {'JAXE_RECORD':WATCH.replace(':c','')}):
            with self.subTest(change=change), self.assertRaises(subprocess.CalledProcessError):
                emit(self.binary, **change)

    def test_invalid_metadata(self):
        p = self.root/'bad.txt'
        for source, target in [(b'pos 2 ',b'pos 3 '), (b'exec 5 ',b'exec 4 '),
                               (b'list 45 ',b'list 31 '), (b'from frame 16',b'from frame 15'),
                               (b'host-present 74',b'host-present -'), (b'mesh 6',b'mesh 65536'),
                               (b'frame 17 flips',b'frame 18 flips'),
                               (b'what mesh 3',b'what mesh 3\n  copy file unread')]:
            with self.subTest(source=source), self.assertRaises(ValueError):
                p.write_bytes(self.raw.replace(source,target))
                export.collect(p)

    def test_cli_sanitizes_and_fails_without_partial_output(self):
        import json
        import sys
        cmd = [sys.executable, '-B', HERE/'export.py', self.index]
        raw = subprocess.check_output(cmd)
        self.assertNotIn(b'0xdeadbeef', raw)
        self.assertNotIn(b'synthetic clear', raw)
        self.assertEqual(json.loads(raw), export.collect(self.index))
        fail = subprocess.run(cmd+['--frames','16','17'],capture_output=True)
        self.assertNotEqual(fail.returncode, 0)
        self.assertFalse(fail.stdout)


if __name__ == '__main__':
    unittest.main()
