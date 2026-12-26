"""Synthetic DXBC metadata. The opaque program stub is never executed."""
import json
from pathlib import Path
from struct import pack
import subprocess
import sys
import tempfile
import unittest

from scan import scan_pair


POSITION = ("SV_Position", 0, 1, 0, 15)
BASE = ("TEXCOORD", 0, 0, 1, 15)
DETAIL = ("TEXCOORD", 1, 0, 2, 15)
TARGET = ("SV_Target", 0, 64, 0, 15)
FULL = [POSITION, BASE, DETAIL]
LEAN = [POSITION, BASE]


def module(stage, attrs, *, vertices=128, stream=0, usage=0, precision=0,
           program=None, psv_flags=0, primitive=False, broken_psv=False):
    inputs, outputs = ([], attrs) if stage == 13 else (attrs, [TARGET])

    def signature(rows):
        hdr = pack("<II", len(rows), 8)
        records = names = b""
        for name, idx, system, row, mask in rows:
            offset = 8 + 32 * len(rows) + len(names)
            records += pack("<6IBBHI", stream, offset, idx, system, 3, row, mask, usage, 0, precision)
            names += name.encode() + b"\0"
        return hdr + records + names

    info = bytearray(48)
    info[24] = stage
    if stage == 13:
        info[12:16] = pack("<HH", vertices, 128)
        info[27] = 2
        info[36:48] = pack("<III", 128, 1, 1)
    info[28:30] = bytes([len(inputs), len(outputs)])
    info[31:33] = bytes(max((e[3] + 1 for e in group), default=0) for group in (inputs, outputs))
    names, indices, descriptors = b"\0", b"", b""
    for name, idx, system, row, mask in inputs + outputs:
        off = 0
        if not system:
            off = len(names)
            names += name.encode() + b"\0"
        kind = {0: 0, 1: 3, 64: 16}[system]
        start = (mask & -mask).bit_length() - 1
        loc = 64 | (start << 4) | bin(mask).count("1")
        descriptors += pack("<II8B", off, len(indices) // 4, 1, row, loc, kind, 3, 0, psv_flags, 0)
        indices += pack("<I", idx + int(broken_psv))
    names += bytes(-len(names) % 4)
    psv = pack("<I", len(info)) + info + pack("<II", 0, len(names)) + names
    psv += pack("<I", len(indices) // 4) + indices + pack("<I", 16) + descriptors
    psv += bytes(info[31] * 16 * ((info[32] + 7) // 8))
    code = pack("<HHI4sIII", 0x66, stage if program is None else program,
                7, b"DXIL", 0x106, 16, 4) + b"BC\xc0\xde"
    chunks = [(b"ISG1", signature(inputs)), (b"OSG1", signature(outputs)),
              (b"PSV0", psv), (b"DXIL", code)]
    if stage == 13:
        chunks.append((b"PSG1", signature([DETAIL] if primitive else [])))
    table = data = b""
    for tag, body in chunks:
        table += pack("<I", 32 + 4 * len(chunks) + len(data))
        data += tag + pack("<I", len(body)) + body
    return b"DXBC" + bytes(16) + pack("<III", 1, 32 + len(table + data), len(chunks)) + table + data


class PairTests(unittest.TestCase):
    def setUp(self):
        self.mesh = module(13, FULL)
        self.color = module(0, LEAN)

    def refused(self, mesh, pixel):
        result = scan_pair(mesh, pixel)
        self.assertEqual(result["status"], "refused", result)
        self.assertTrue(result["reason"])
        self.assertEqual((result["candidate_count"], result["declared_bytes_upper_bound"]), (0, 0))

    def test_same_mesh_two_consumers_and_reduced_variant(self):
        water = module(0, FULL, usage=0)
        result = scan_pair(self.mesh, self.color)
        self.assertEqual(result["candidates"], [dict(semantic="TEXCOORD", row=2, index=1)])
        self.assertEqual(result["candidate_components"], 4)
        self.assertEqual(result["declared_bytes_upper_bound"], 2048)
        self.assertEqual(result["declared_vertex_bytes"], 6144)
        for mesh, pixel in [(self.mesh, water), (module(13, LEAN), self.color)]:
            result = scan_pair(mesh, pixel)
            self.assertEqual((result["status"], result["candidates"]), ("ok", []))
        self.refused(module(13, LEAN), water)

    def test_read_mask_cannot_make_a_declared_input_dead(self):
        for usage in [0, 1, 15]:
            pixel = module(0, LEAN + [("texCoord", 1, 0, 2, 15)], usage=usage)
            result = scan_pair(self.mesh, pixel)
            self.assertEqual((result["status"], result["candidate_count"]), ("ok", 0))

    def test_rounded_capacity_and_limit(self):
        for count, expected in [(1, 512), (32, 512), (33, 1024), (128, 2048), (256, 4096)]:
            result = scan_pair(module(13, FULL, vertices=count), self.color)
            self.assertEqual(result["declared_bytes_upper_bound"], expected)
        for count in [0, 257]:
            self.refused(module(13, FULL, vertices=count), self.color)
        lots = [POSITION] + [("TEXCOORD", i, 0, i + 1, 15) for i in range(8)]
        self.refused(module(13, lots, vertices=256), self.color)

    def test_packed_partial_and_other_semantics_are_excluded(self):
        rows = LEAN + [("TEXCOORD", 1, 0, 2, 3), ("TEXCOORD", 2, 0, 2, 12),
                       ("TEXCOORD", 3, 0, 3, 7), ("COLOR", 0, 0, 4, 15)]
        result = scan_pair(module(13, rows), self.color)
        self.assertEqual((result["status"], result["candidates"]), ("ok", []))

    def test_inconsistent_output_flags(self):
        pixel = bytearray(self.color)
        pixel[pixel.index(b"PSV0") + 12] = 1
        self.refused(self.mesh, bytes(pixel))
        self.refused(module(13, FULL, usage=15), module(0, LEAN, usage=15))

    def test_bad_linkage_or_position(self):
        for row in [("TEXCOORD", 0, 0, 2, 15), ("TEXCOORD", 0, 0, 1, 3),
                    ("TEXCOORD", 3, 0, 1, 15), ("SV_Position", 1, 1, 1, 15)]:
            self.refused(self.mesh, module(0, [POSITION, row]))
        self.refused(module(13, [BASE]), module(0, [BASE]))
        self.refused(module(13, [("SV_Position", 0, 0, 0, 15), BASE]), self.color)

    def test_duplicate_and_overlapping_declarations(self):
        for row in [("texcoord", 1, 0, 3, 15), ("COLOR", 0, 0, 2, 3)]:
            self.refused(module(13, FULL + [row]), self.color)

    def test_geometry_stream_primitive_and_ambiguous_psv(self):
        for options in [dict(stream=1), dict(program=2), dict(primitive=True), dict(precision=1),
                        dict(psv_flags=1), dict(broken_psv=True)]:
            self.refused(module(13, FULL, **options), self.color)
        self.refused(self.mesh, module(0, LEAN, program=2))
        self.refused(self.mesh, module(0, LEAN, broken_psv=True))
        self.refused(self.color, self.mesh)

    def test_corrupt_containers_decline(self):
        for n in range(len(self.mesh)):
            self.refused(self.mesh[:n], self.color)
        for pos, replace in [(32, pack("<I", 4)), (36, self.mesh[32:36]),
                             (self.mesh.index(b"PSV0"), b"ISG1"),
                             (self.mesh.index(b"OSG1") + 20, pack("<I", 0)),
                             (self.mesh.index(b"OSG1") + 4, pack("<I", 99999))]:
            self.refused(self.mesh[:pos] + replace + self.mesh[pos + 4:], self.color)

    def test_cli_success_and_refusal_are_machine_readable(self):
        here = Path(__file__).resolve().parent
        with tempfile.TemporaryDirectory(dir=here) as tmp:
            mesh, pixel = Path(tmp) / "mesh.dxil", Path(tmp) / "pixel.dxil"
            mesh.write_bytes(self.mesh)
            for data, status, code in [(self.color, "ok", 0), (b"bad", "refused", 2)]:
                pixel.write_bytes(data)
                proc = subprocess.run([sys.executable, "-B", here / "scan.py", mesh, pixel],
                                      capture_output=True, text=True)
                self.assertEqual(proc.returncode, code, proc.stderr)
                self.assertEqual(json.loads(proc.stdout)["status"], status)


if __name__ == "__main__":
    unittest.main()
