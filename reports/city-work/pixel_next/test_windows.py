from pathlib import Path
import re
import subprocess as sp
import tempfile
import unittest
from pixel_windows import analyze


class Screen(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        def listing(path):
            return sp.check_output(['dxc','-dumpbin',str(path)],text=True)
        cls.positive=listing(Path('A/16712191/0.dxil'))
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)/'fixture.dxil'
            sp.run(['dxc','-T','ps_6_6','-E','main','-DMODE=0','metadata.hlsl','-Fo',p], check=True)
            sp.run(['dxv',p],stdout=sp.PIPE,check=True)
            cls.both=listing(p)

    def test_metadata(self):
        self.assertEqual(analyze(self.both)['stride_shift_same_offset_in_block'],1)
        s=self.both
        i=s.index('  %10 = call %dx.types.ResRet.')
        self.assertEqual(analyze(s[:i]+'; <label>:27\n'+s[i:])['stride_shift_same_offset_in_block'],0)
        self.assertEqual(analyze(s[:i]+s[i:].replace('i32 %5,','i32 %7,',1))['stride_shift_same_offset_in_block'],0)

    def test_overlap(self):
        self.assertEqual(analyze(self.positive)['host_overlap_pairs'],1)
        for k in ('i32 66','i32 64','i32 72','i32 %offset','i32 4294967292'):
            self.assertEqual(analyze(self.positive.replace('i32 68,',k+','))['host_overlap_pairs'],0)
        for sep in ('; <label>:12','call void @dx.op.barrier()', 'call void @dx.op.discard()','store i32 1, i32* %ptr'):
            self.assertEqual(analyze(self.positive.replace('  %6 = call',sep+'\n  %6 = call'))['host_overlap_pairs'],0)
        self.assertEqual(analyze(self.positive.replace('%3, 1','%3, 4'))['host_overlap_pairs'],0)
        self.assertEqual(analyze(self.positive.replace('i32 11, i32 0','i32 4107, i32 0'))['host_overlap_pairs'],0)

    def test_trailing(self):
        self.assertEqual(analyze(self.positive)['trailing_words'],0)
        self.assertEqual(analyze(self.positive.replace('%3, 1','%3, 0'))['trailing_words'],1)


if __name__ == '__main__':
    unittest.main()
