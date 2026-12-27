import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import width

WIDE = """; NumThreads=(128,1,1)
define void @main() {
  %1 = add i32 1, 2
  %2 = add i32 128, 1
  call void @dx.op.setMeshOutputCounts(i32 168, i32 %1, i32 %2)  ; SetMeshOutputCounts
  ret void
}
declare void @dx.op.setMeshOutputCounts(i32, i32, i32) #3
!dx.shaderModel = !{!6}
!dx.entryPoints = !{!7}
!6 = !{!"ms", i32 6, i32 6}
!7 = !{void ()* @main, !"main", null, null, !13}
!12 = !{!15, i32 128, i32 128, i32 2, i32 0}
!13 = !{i32 0, i64 128, i32 9, !14, i32 11, !16}
!14 = !{!15, i32 128, i32 256, i32 2, i32 0}
!15 = !{i32 128, i32 1, i32 1}
!16 = !{i32 32}
"""
FIXED = WIDE.replace("i32 %1, i32 %2", "i32 128, i32 256")


class WidthTest(unittest.TestCase):
    def test_follow_entry_references(self):
        self.assertTrue(width.inspect(WIDE)["wide_dynamic"])
        self.assertFalse(width.inspect(WIDE.replace("9, !14", "9, !12"))["wide"])
        fixed = width.inspect(FIXED)
        self.assertEqual((fixed["wide"], fixed["wide_dynamic"], fixed["counts"]), (True, False, "fixed"))

    def test_reject_incomplete_inconsistent_or_ambiguous(self):
        for old, new in [('!"ms"', '!"ps"'), ('!{!7}', '!{!7, !8}'), ("9, !14", "9, !42"),
                         ("i32 9, !14", "i32 9, !14, i32 9, !12"), ("(128,1,1)", "(64,1,1)"),
                         ("i32 256", "i32 257"), ("i32 %2", "i32 undef"), ("i32 %2", "i32 128"),
                         ("%1 =", "%8 ="), ("i32 168", "i32 0"), ("call void", "call void @dx.op.setMeshOutputCounts()\n call void"),
                         ("ret void", ""), ("declare void", "declare i32"),
                         ("!16 =", "!16 = !{i32 32}\n!16 =")]:
            with self.subTest(old=old), self.assertRaises(ValueError):
                width.inspect(WIDE.replace(old, new))
        with self.assertRaises(ValueError):
            width.inspect(FIXED.replace("i32 168, i32 128", "i32 168, i32 129"))

    def test_exit_codes_and_failed_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            a, b, c = (Path(tmp)/name for name in ("fixed.ll", "wide.ll", "missing.ll"))
            a.write_bytes(FIXED.encode("utf-16"))
            b.write_text(WIDE)
            for paths, expected in [([a], 0), ([a, b], 1), ([c, b], 2)]:
                r = subprocess.run([sys.executable, "-B", width.__file__, *paths], text=True, capture_output=True)
                self.assertEqual(r.returncode, expected)
                data = json.loads(r.stdout)
                self.assertEqual(data["wide_dynamic"], int(b in paths))
                self.assertEqual(data["unknown"], int(c in paths))
                self.assertNotIn(tmp, r.stdout)


if __name__ == "__main__":
    unittest.main()
