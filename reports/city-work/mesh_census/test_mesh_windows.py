"""Test using a synthetic dxc listing. Mutants are text-only parser fixtures."""
from pathlib import Path
import json
import subprocess as sp
import sys
import tempfile
import unittest

from mesh_windows import analyze


EXAMPLE = """; Mesh Shader
define void @main() {
  %1 = call i32 @dx.op.flattenedThreadIdInGroup.i32(i32 96)
  %2 = call i32 @dx.op.groupId.i32(i32 94, i32 0)
  call void @dx.op.setMeshOutputCounts(i32 168, i32 128, i32 128)
  %3 = call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind { i32 0, i32 0, i32 0, i8 2 }, i32 0, i1 false)
  %4 = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %3, %dx.types.ResourceProperties { i32 13, i32 32 })
  %5 = call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32(i32 59, %dx.types.Handle %4, i32 0)
  %6 = extractvalue %dx.types.CBufRet.i32 %5, 1
  %7 = and i32 %6, 1023
  %8 = lshr i32 %6, 6
  %9 = and i32 %8, 2097136
  %10 = and i32 %2, 33554431
  %11 = add i32 %10, %9
  %12 = extractvalue %dx.types.CBufRet.i32 %5, 0
  %23 = and i32 1, %6
  %24 = icmp ne i32 %23, 0
  br i1 %24, label %26, label %25
; <label>:25
  br label %34
; <label>:26
  %27 = call %dx.types.Handle @dx.op.createHandleFromHeap(i32 218, i32 %7, i1 false, i1 false)
  %28 = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %27, %dx.types.ResourceProperties { i32 10, i32 1033 })
  %29 = call %dx.types.ResRet.f32 @dx.op.bufferLoad.f32(i32 68, %dx.types.Handle %28, i32 %11, i32 undef)
  %30 = extractvalue %dx.types.ResRet.f32 %29, 0
  %31 = bitcast float %30 to i32
  %32 = call i32 @dx.op.waveReadLaneFirst.i32(i32 118, i32 %31)
  %33 = and i32 %32, 65535
  br label %34
; <label>:34
  %35 = phi i32 [ 0, %25 ], [ %33, %26 ]
  %36 = shl i32 %35, 4
  %37 = add i32 12, %36
  %56 = call i32 @dx.op.binary.i32(i32 40, i32 %37, i32 2147483584)
  %57 = call %dx.types.ResRet.f32 @dx.op.rawBufferLoad.f32(i32 139, %dx.types.Handle %55, i32 %56, i32 undef, i8 1, i32 4)
  ret void
}
"""


def profile(old=None, new=None):
    if old and EXAMPLE.count(old)!=1:
        raise ValueError(old)
    (report,) = analyze(EXAMPLE.replace(old,new) if old else EXAMPLE)
    return report


class Census(unittest.TestCase):
    def test_group_chain(self):
        self.assertEqual(profile(),('typed_bitcast_10_1033','low10','b0[0].y','2','group_address',
                                    'same_masked_b0','low16_stride16_offset12_raw','same_block','zw'))
        self.assertEqual(profile('i32 %6, 1023','i32 1023, %6'), profile())
        self.assertEqual(profile('i32 %10, %9','i32 %9, %10'), profile())

    def test_safe_clamp(self):
        old = '%7 = and i32 %6, 1023'
        prefix = '%slot = and i32 %6, 1023\n %7 = call i32 @dx.op.binary.i32(i32 40, i32 %slot, i32 '
        self.assertEqual(profile(old,prefix+'2097151)'),profile())
        self.assertNotIn('group_address',profile(old,prefix+'511)'))
        self.assertEqual(profile('i32 %23, 0','i32 0, %23'),profile())

    def test_address_changes(self):
        for old,new in (('i32 10, i32 1033','i32 4106, i32 1033'), ('false, i1 false','false, i1 true'),
                        ('i32 %6, 1023','i32 %6, 2047'),('i32 %6, 6','i32 %12, 6'),
                        ('i32 %2, 33554431','i32 %1, 33554431'),('i32 %8, 2097136','i32 %8, 2097135'),
                        ('i32 %11, i32 undef','i32 %1, i32 undef'),('i32 %6, 1023','i32 %1, 1023'),
                        ('f32 %29, 0','f32 %29, 1'), ('i32 %31)','i32 %1)'),
                        ('i32 0, i8 2','i32 1, i8 2')):
            with self.subTest(old=old):
                self.assertNotIn('group_address',profile(old,new))

    def test_cb_occupancy(self):
        self.assertEqual(profile('i32 13, i32 32','i32 13, i32 12')[-1],'z')
        self.assertEqual(profile('%4, i32 0)','%4, i32 %1)')[2:4],('unknown','unknown'))
        self.assertEqual(profile('ret void','%70 = extractvalue %dx.types.CBufRet.i32 %5, 2\n ret void')[-1],'w')
        self.assertEqual(profile('ret void','%70 = call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32(i32 59, %dx.types.Handle %4, i32 %1)\n ret void')[3],'unknown')
        self.assertEqual(profile('%7 = and i32 %6','%t = select i1 true, i32 %6, i32 %12\n %7 = and i32 %t')[2],'ambiguous')

    def test_guard_and_terminal(self):
        self.assertEqual(profile('i32 1, %6','i32 1, %12')[5], 'masked_b0')
        self.assertEqual(profile('i32 1, %6','i32 1, %1')[5], 'masked_other')
        self.assertEqual(profile('i32 %32, 65535','i32 %32, 255')[6], 'unknown')
        self.assertEqual(profile('i32 %35, 4','i32 %35, 3')[6], 'low16')
        self.assertEqual(profile('i32 %56, i32 undef','i32 %1, i32 undef')[6], 'low16_stride16_offset12')
        self.assertEqual(profile('ret void','%80 = add i32 %32, 1\n ret void')[6], 'mixed_users')

    def test_cli_partial_failure_and_privacy(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            script = Path(__file__).with_name('mesh_windows.py')
            cmd = [sys.executable,'-B',str(script),d,d]
            (root/'private-name.ll').write_text(EXAMPLE,encoding='utf-8-sig')
            (root/'other.ll').write_text('; Pixel Shader\n',encoding='utf8')
            ok = json.loads(sp.check_output(cmd))
            self.assertEqual((ok['files'],ok['non_mesh'],ok['guarded_chain']), (2,1,1))
            (root/'private-name.ll').write_text(EXAMPLE.replace('\n','\r\n'), encoding='utf-16', newline='')
            self.assertEqual(json.loads(sp.check_output(cmd)), ok)
            (root/'damaged.ll').write_text(EXAMPLE[:-3])
            run = sp.run(cmd,capture_output=True,text=True)
            self.assertEqual(run.returncode,1)
            self.assertEqual(json.loads(run.stdout)['unreadable'],1)
            self.assertNotIn('private-name',run.stdout+run.stderr)
            self.assertNotIn(d,run.stdout+run.stderr)


if __name__ == '__main__':
    unittest.main()
