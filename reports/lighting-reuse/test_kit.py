"""Tests of the Python parts. No shader compiler or driver needed.  python3 -B -m unittest discover -s <this folder>"""
import contextlib
import io
import re
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import audit  # noqa: E402
import class4  # noqa: E402
import flow  # noqa: E402
import isa  # noqa: E402
import reference  # noqa: E402
import run  # noqa: E402

LOAD = "call %dx.types.ResRet.i32 @dx.op.rawBufferLoad.i32(i32 139, %dx.types.Handle %2, i32 {}, i32 undef, i8 1, i32 4)"
# One pre-tested loop that reads the same dword on every pass and a moving one behind a test of the lane.
LISTING = f"""; NumThreads=(8,4,1)
define void @main() {{
  %1 = call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind {{ i32 4, i32 4, i32 1, i8 0 }}, i32 4, i1 false)
  %2 = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %1, %dx.types.ResourceProperties {{ i32 11, i32 0 }})
  %3 = call i32 @dx.op.flattenedThreadIdInGroup.i32(i32 96)  ; FlattenedThreadIdInGroup()
  %4 = call i32 @dx.op.groupId.i32(i32 94, i32 0)  ; GroupId(component)
  br label %5

; <label>:5                                       ; preds = %10, %0
  %6 = phi i32 [ 0, %0 ], [ %11, %10 ]
  %7 = {LOAD.format("%4")}
  %8 = icmp eq i32 %6, %3
  br i1 %8, label %9, label %10

; <label>:9                                       ; preds = %5
  ret void

; <label>:10                                      ; preds = %5
  %11 = add nuw nsw i32 %6, 1
  %12 = {LOAD.format("%11")}
  br label %5
}}
"""

# Two dwords stored by every lane, one of them through a float pointer, and read behind a barrier at an unknown index.
STAGED = """; NumThreads=(8,4,1)
@"\\01?staged@@3PAIA" = external addrspace(3) global [2 x i32], align 4
define void @main() {
  %1 = call i32 @dx.op.groupId.i32(i32 94, i32 0)  ; GroupId(component)
  store i32 %1, i32 addrspace(3)* getelementptr inbounds ([2 x i32], [2 x i32] addrspace(3)* @"\\01?staged@@3PAIA", i32 0, i32 0), align 4
  store float 1.0, float addrspace(3)* bitcast (i32 addrspace(3)* getelementptr inbounds ([2 x i32], [2 x i32] addrspace(3)* @"\\01?staged@@3PAIA", i32 0, i32 1) to float addrspace(3)*), align 4
  call void @dx.op.barrier(i32 80, i32 9)  ; Barrier(barrierMode)
  %3 = call i32 @dx.op.flattenedThreadIdInGroup.i32(i32 96)  ; FlattenedThreadIdInGroup()
  %4 = getelementptr [2 x i32], [2 x i32] addrspace(3)* @"\\01?staged@@3PAIA", i32 0, i32 %3
  %5 = bitcast i32 addrspace(3)* %4 to float addrspace(3)*
  %6 = load float, float addrspace(3)* %5, align 4
  ret void
}
"""


class Flow(unittest.TestCase):
    def test_nested_loops(self):
        graph = {0: [1], 1: [2, 5], 2: [3], 3: [2, 4], 4: [1], 5: []}
        self.assertEqual(flow.loops(graph, 0), {1: {1, 2, 3, 4}, 2: {2, 3}})
        self.assertEqual(flow.depth(flow.loops(graph, 0)), {1: 1, 2: 2, 3: 2, 4: 1})
        self.assertEqual(flow.dominators(graph, 0)[4], {0, 1, 2, 3, 4})

    def test_two_entries_are_refused(self):
        with self.assertRaises(ValueError):
            flow.loops({0: [1, 2], 1: [2], 2: [1]}, 0)


class Isa(unittest.TestCase):
    # s_cbranch_scc1 jumps back over itself and two one-word instructions: 0xfffd
    TEXT = "\n".join(f"{k}: 1" for k in isa.STATS) + """
    s_load_dwordx4 s[0:3], s[0:1], 0x0                  ; f4080000 fa000000
    s_nop 0                                             ; bf800000
    ds_read2_b32 v0, v1, v2 offset1:1                   ; d8dc0100
    s_cbranch_scc1 BB1                                  ; bf85fffd
    s_endpgm                                            ; bf810000
"""

    def test_counts_inside_the_loop_only(self):
        r = isa.measure(self.TEXT, 10)
        self.assertEqual((r["loops"], r["smem_dw"], r["loop_smem"]), (1, 4, 0))
        self.assertEqual((r["lds_load"], r["loop_lds_load"], r["loop_lds_load_dw"]), (1, 1, 2))

    def test_branches_come_from_the_binary(self):
        blank = self.TEXT.replace("bf85fffd", "bf850000")
        self.assertEqual(isa.measure(blank, 10)["loops"], 0)
        words = (0xf4080000, 0xfa000000, 0xbf800000, 0xd8dc0100, 0xbf85fffd, 0xbf810000)
        blob = b"head" + b"".join(w.to_bytes(4, "little") for w in words)
        self.assertEqual(isa.measure(blank, 10, blob)["loop_lds_load"], 1)
        with self.assertRaises(ValueError):
            isa.measure(blank, 10, blob.replace(b"\x00\x01\xdc\xd8", b"\x00\x02\xdc\xd8"))

    def test_unknown_words_are_refused(self):
        with self.assertRaises(ValueError):
            isa.measure(self.TEXT.replace("s_nop 0 ", "(invalid instruction)"), 10)


class Reference(unittest.TestCase):
    def test_the_picture_does_not_depend_on_the_layout(self):
        a, b = (reference.Case("x", 32, 16) for _ in range(2))
        b.table, b.row, b.first, b.shift = (0x1240, 0x5e60), 7, 9, {"k0": 4}
        self.assertEqual(a.build().expected()[0], b.build().expected()[0])
        with tempfile.TemporaryDirectory() as folder:
            texts = [c.write(Path(folder), "c").read_text() for c in (a, b)]
        self.assertNotEqual(*texts)

    def test_the_inputs_reach_both_edges(self):
        tallies = [c.expected()[1] for c in reference.cases(32, 16).values()]
        self.assertTrue(all(any(t[k] for t in tallies) for k in reference.OUTCOMES))
        edges = reference.cases(32, 16)["edges"]
        below = edges.pixels[edges.width * edges.height:]
        self.assertTrue(below and not any(p & 32 for p in below))       # a lane that forgot the edge would shade them

    def test_every_live_dword_changes_in_every_pass(self):
        light, tally = [0, 0, 0, 1], dict.fromkeys(reference.OUTCOMES, 0)
        a, b = (reference.shade(1, [light], [[0] * 2] * 2, 2, live, dict(tally)) for live in (8, 9))
        self.assertNotEqual(a, b)

    def test_one_constant_changes_the_picture(self):
        case = reference.Case("x", 32, 16).build()
        before = case.expected()[0]
        case.memory[0][case.places[0][31]] ^= 1
        self.assertNotEqual(before, case.expected()[0])
        self.assertNotEqual(case.expected()[0], case.expected(wrong=2)[0])


class Class4(unittest.TestCase):
    TEXT = (HERE.parents[1] / class4.FILE).read_text()

    def test_forms(self):
        self.assertEqual(class4.derive(self.TEXT, "shipped").count("march_k["), self.TEXT.count("march_k["))
        for form in ("register", "ordinary"):
            text = re.sub(r"//.*", "", class4.derive(self.TEXT, form))
            self.assertEqual((text.count("march_k"), text.count("groupshared"), text.count("Barrier")), (0, 0, 0), form)
        kept = class4.derive(self.TEXT, "constants")
        self.assertEqual((kept.count("\nuint use_"), kept.count("GroupMemoryBarrierWithGroupSync()")), (26, 1))

    def test_another_shape_is_refused(self):
        for old, new in ((class4.BARRIER, ""), ("march_k[3]", "march_k[ud[0].x]"), ("march_k[4] =", "march_k[5] =")):
            with self.assertRaises((ValueError, KeyError)):
                class4.derive(self.TEXT.replace(old, new), "register")

    def test_every_view_has_one_table_entry(self):
        kinds = class4.views(self.TEXT)
        self.assertEqual((len(kinds), sum(k.startswith("rw") for k in kinds.values())), (52, 10))


class Audit(unittest.TestCase):
    def test_a_repeated_and_a_moving_read(self):
        r = audit.census(LISTING)
        self.assertEqual((r["verdict"], r["loop"][0]["fixed"], r["loop"][0]["moving"]), ("open", 1, 1))
        self.assertEqual((r["loop"][0]["fixed_not_unconditional"], r["loop"][0]["fixed_every_pass_dwords"]), (0, 1))

    def test_a_read_behind_a_way_out_is_not_on_every_pass(self):
        row = audit.census(LISTING.replace("i32 %4,", "i32 %3,").replace("i32 %11, i32 undef", "i32 %4, i32 undef"))["loop"][0]
        self.assertEqual((row["fixed"], row["unproved"], row["fixed_every_pass_dwords"]), (1, 1, 0))

    def test_only_the_tables_of_the_translator_are_host_tables(self):
        old = "{ i32 4, i32 4, i32 1, i8 0 }"
        for new, want in ((old, 0), ("{ i32 252, i32 252, i32 1, i8 0 }", 1), ("{ i32 253, i32 253, i32 1, i8 0 }", 1),
                          ("{ i32 252, i32 252, i32 0, i8 0 }", 0), ("{ i32 250, i32 255, i32 1, i8 0 }", 0)):
            row = audit.census(LISTING.replace(old, new))["loop"][0]
            self.assertEqual((row["fixed"], row["fixed_host_tables"]), (1, want), new)

    def test_constant_buffer_rows_count_but_user_data_does_not(self):
        load = LOAD.format("%4")
        rows = LISTING.replace(load, "call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32(i32 59, "
                                     "%dx.types.Handle %2, i32 %4)", 1)
        row = audit.census(rows.replace("i32 1, i8 0 }", "i32 1, i8 2 }"))["loop"][0]
        self.assertEqual((row["fixed"], row["fixed_constant_rows"], row["user_data_rows"]), (1, 1, 0))
        row = audit.census(rows.replace("i32 4, i32 4, i32 1, i8 0 }", "i32 0, i32 0, i32 0, i8 2 }"))["loop"][0]
        self.assertEqual((row["fixed"], row["fixed_constant_rows"], row["user_data_rows"]), (0, 0, 1))

    def test_image_and_buffer_atomics_differ(self):
        atomic = "  %99 = call i32 @dx.op.atomicBinOp.i32(i32 78, %dx.types.Handle %2, i32 0, i32 0, i32 0, i32 0, i32 1)\n"
        text = LISTING.replace("  ret void", atomic + "  ret void")
        self.assertEqual(audit.census(text)["refused"], ["a buffer write or atomic may alias the constants"])
        r = audit.census(text.replace("i32 11, i32 0", "i32 4097, i32 0"))      # a writable Texture1D
        self.assertEqual((r["image_writes"], r["buffer_writes"], r["refused"]), (1, 0, []))

    def test_staged_dwords_need_the_right_barrier_and_a_store_each(self):
        self.assertEqual(audit.census(STAGED)["refused"], [])
        for mode, ok in ((9, True), (11, True), (3, False), (8, False), (1, False)):
            r = audit.census(STAGED.replace("i32 80, i32 9", f"i32 80, i32 {mode}"))
            self.assertEqual(r["refused"] == [], ok, mode)
        missing = "a groupshared read of a dword that is not proved to be stored"
        for old, new in (("i32 0, i32 1) to", "i32 0, i32 0) to"), ("[2 x i32]", "[3 x i32]"), ("[2 x i32]", "[2 x <2 x i32>]")):
            self.assertIn(missing, audit.census(STAGED.replace(old, new))["refused"], new)
        self.assertEqual(audit.census(STAGED.replace("i32 0, i32 1) to", "i32 0, i32 0) to")
                                      .replace("i32 0, i32 %3", "i32 0, i32 0"))["refused"], [])

    def test_what_stops_a_read_from_counting(self):
        for old, new, field in (("i32 11, i32 0", "i32 4107, i32 0", "writable_view"), ("i32 %4,", "i32 %3,", "unproved")):
            row = audit.census(LISTING.replace(old, new))["loop"][0]
            self.assertEqual((row["fixed"], row[field] > 0), (0, True), field)

    def test_unknown_effects_and_shapes_are_refused(self):
        for call, ok in (("call void @dx.op.anything.i32(i32 999)", False), ("call void @other(i32 1)", False),
                         ("%99 = call i32 @dx.op.anything.i32(i32 999)", False), ("%99 = call i32 @other()", False),
                         ("%99 = call i32 @dx.op.threadId.i32(i32 93, i32 0)", True),
                         ("call void @llvm.lifetime.start(i64 4, i8* undef)", True)):
            r = audit.census(LISTING.replace("  ret void", f"  {call}\n  ret void"))
            self.assertEqual(r["refused"], [] if ok else ["an instruction with unknown side effects"], call)
        for old, new in (("  ret void", "  resume void"), ("NumThreads", "Nothing"), ("define void", "define i32")):
            with self.assertRaises(ValueError):
                audit.census(LISTING.replace(old, new))


class Pairs(unittest.TestCase):
    def test_room_gains_and_losses(self):
        def row(chip, form, waves, need):
            return dict(chip=chip, backend="aco", shader=f"{form} N=8 LIVE=8 LOOP=0", waves=waves, vgpr_pressure=need,
                        vgpr_spills=0, sgpr_spills=0)
        rows = [row("a", "ORDINARY", 16, 10), row("a", "ALL", 16, 14), row("b", "ORDINARY", 8, 90),
                row("b", "ALL", 9, 80), row("b", "SCALAR", 11, 85), row("b", "VALUE", 10, 70)]
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            run.pairs(rows)
        for base, room, more, fewer, waves, need in (("ORDINARY", 1, 1, 0, "+0 to +1", "-10 to +4"),
                                                     ("BEST", 1, 0, 1, "-2 to +0", "-5 to +4")):
            self.assertIn(f"| aco | LOOP=0 | ALL | {base} | 2 | {room} | {more} | {fewer} | {waves} | {need} | 0 | 0 | 0 "
                          "| 0 |", out.getvalue())


if __name__ == "__main__":
    unittest.main()
