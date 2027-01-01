import unittest

from lane_indices import Shader

HEAP = "call %dx.types.Handle @dx.op.createHandleFromHeap(i32 218, i32 {}, i1 false, i1 {})"
LANE = "%1 = call i32 @dx.op.waveGetLaneIndex(i32 111)  ; WaveGetLaneIndex()"
READ = "{} = call i32 @dx.op.rawBufferLoad.i32(i32 139, %dx.types.Handle {}, i32 {}, i32 undef, i8 1, i32 4)"
VIEW = "%2 = call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind zeroinitializer, i32 252, i1 false)"


def shader(*blocks):
    """A listing of `main` from blocks of lines; the first is the entry, the others (number, lines)."""
    out = ["define void @main() {"] + ["  " + x for x in blocks[0]]
    for name, lines in blocks[1:]:
        out += ["", f"; <label>:{name}                 ; preds = %0"] + ["  " + x for x in lines]
    return Shader("\n".join(out + ["  ret void", "}"]))


class LaneIndexTests(unittest.TestCase):
    def counts(self, s):
        wrong, maybe, marked, count = s.report()
        return len(wrong), maybe, marked, count

    def test_a_slot_read_at_a_lanes_own_address_needs_the_mark(self):
        for mark, wrong in (("false", 1), ("true", 0)):
            s = shader([LANE, VIEW, "%3 = mul i32 %1, 116", READ.format("%4", "%2", "%3"),
                        "%5 = " + HEAP.format("%4", mark)])
            self.assertEqual(self.counts(s), (wrong, 0, 1 - wrong, 1))

    def test_a_slot_all_lanes_read_alike_needs_none(self):
        first = "%3 = call i32 @dx.op.waveReadLaneFirst.i32(i32 118, i32 %1)"
        s = shader([LANE, VIEW, first, READ.format("%4", "%2", "%3"), "%5 = " + HEAP.format("%4", "false")])
        self.assertEqual(self.counts(s), (0, 0, 0, 1))

    def test_a_handle_joined_from_two_marked_ones_has_lost_the_mark(self):
        # What dxc 1.10 makes of one index marked in both branches.
        s = shader([LANE, VIEW, READ.format("%3", "%2", "%1"), "%4 = icmp eq i32 %3, 7",
                    "br i1 %4, label %5, label %7"],
                   (5, ["%6 = " + HEAP.format("%3", "true"), "br label %9"]),
                   (7, ["%8 = " + HEAP.format("%3", "true"), "br label %9"]),
                   (9, ["%10 = phi i32 [ %3, %5 ], [ %3, %7 ]", "%11 = " + HEAP.format("%10", "false")]))
        self.assertEqual(self.counts(s), (1, 0, 2, 3))

    def branch(self, a, b):
        return shader([LANE, VIEW, READ.format("%3", "%2", "0"), READ.format("%4", "%2", "4"),
                       "%5 = icmp eq i32 %1, 0", "br i1 %5, label %6, label %7"],
                      (6, ["br label %8"]), (7, ["br label %8"]),
                      (8, [f"%9 = phi i32 [ {a}, %6 ], [ {b}, %7 ]", "%10 = " + HEAP.format("%9", "false")]))

    def test_lanes_that_took_different_ways_differ_only_by_what_the_ways_give(self):
        self.assertEqual(self.counts(self.branch("%3", "%4")), (1, 0, 0, 1))
        self.assertEqual(self.counts(self.branch("5", "9")), (1, 0, 0, 1))
        self.assertEqual(self.counts(self.branch("%3", "%3")), (0, 0, 0, 1))
        self.assertEqual(self.counts(self.branch("%3", "0")), (0, 1, 0, 1))

    def test_a_word_worked_out_anew_in_each_branch_is_one_value(self):
        def each(row, shift):
            word = "call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32(i32 59, %dx.types.Handle %2, i32 {})"
            return shader([LANE, VIEW, "%5 = icmp eq i32 %1, 0", "br i1 %5, label %6, label %7"],
                          (6, ["%10 = " + word.format(1), "%11 = extractvalue %dx.types.CBufRet.i32 %10, 0",
                               "%12 = lshr i32 %11, 5", "br label %8"]),
                          (7, ["%20 = " + word.format(row), "%21 = extractvalue %dx.types.CBufRet.i32 %20, 0",
                               f"%22 = lshr i32 %21, {shift}", "br label %8"]),
                          (8, ["%9 = phi i32 [ %12, %6 ], [ %22, %7 ]", "%30 = " + HEAP.format("%9", "false")]))
        self.assertEqual(self.counts(each(1, 5)), (0, 0, 0, 1))
        self.assertEqual(self.counts(each(2, 5)), (1, 0, 0, 1), "another word")
        self.assertEqual(self.counts(each(1, 4)), (1, 0, 0, 1), "another shift")

    def loop(self, until):
        return shader([LANE, VIEW, "br label %3"],
                      (3, ["%4 = phi i32 [ 0, %0 ], [ %5, %3 ]", "%5 = add i32 %4, 1",
                           f"%6 = icmp ult i32 %5, {until}", "br i1 %6, label %3, label %7"]),
                      (7, [READ.format("%8", "%2", "%4"), "%9 = " + HEAP.format("%8", "false")]))

    def test_a_value_differs_once_lanes_leave_its_loop_at_different_passes(self):
        self.assertEqual(self.counts(self.loop("%1")), (1, 0, 0, 1))
        self.assertEqual(self.counts(self.loop("8")), (0, 0, 0, 1))


if __name__ == "__main__":
    unittest.main()
