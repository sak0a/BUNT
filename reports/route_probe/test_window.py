import csv
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import route
import window


CITY = "43d415d43883e17f5246dc12e252a880d1111ce58db753164bbaf0ba775138b6"
FULL = "078f41266a08121ba6070ddeaf4587ff88bdd658c44db7959436ff2f63ac9e18"


def fixture(bundle, folder, full=False):
    bundle.mkdir(exist_ok=True)
    plan, txt = route.build()
    (bundle/"route.txt").write_bytes(txt.encode())
    (bundle/"manifest.json").write_text(json.dumps(plan))
    folder.mkdir()
    _, args, desc, start = window.selection(bundle, full)
    duration = 234.931 if full else 69.085
    log = [
        desc, "detached camera v2, route heading, pitch -8 deg, vertical FOV 60 deg, "
              "depth of field off, player left in place",
        f"viewport check required route_blake3={FULL if full else CITY}",
        f"fly {args} -> fly: detached camera from {' '.join(args.split()[:3])}, "
        f"{'4698.6' if full else '1381.7'} m in all",
        "lap 1 start unix=1000.000 utc=synthetic",
        "viewport check pass tracked=500 samples=500 missing=0 stalled=false last_frames=Some((500, 499))",
        "detached=true camera mismatches=0",
        f"lap 1 end unix={1000+duration:.3f} utc=synthetic (finished)",
        "fly: finished: synthetic", "fly deaths/respawns seen 0",
    ]
    (folder/"tp-log.txt").write_bytes("".join(f"00:00:00 {s}\r\n" for s in log).encode())
    (folder/"done.txt").write_text("drive benchmark done\n")
    fields = sorted(window.drive.COLUMNS) + ["card_busy_pct", "gpu_wait_ms", "thread1"]
    with (folder/"perf.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=fields)
        writer.writeheader()
        for i in range(int(duration)+2):
            values = [20000]*50
            if i == start + 8:
                values[10:20] = [19000, 21000, 120000, 18000, 22000]
            if i in (start, start+32):
                values = [500000, 500000]
            writer.writerow(dict(unix_ms=1000000+1000*i, present_us=" ".join(map(str, values)),
                                 shader_cache_misses=i, pipelines_making=1, vram_used_mb=6800,
                                 vram_budget_mb=8200, dropped=0, card_busy_pct="NaN",
                                 gpu_wait_ms="4.25", thread1="redacted-label",
                                 present_max_ms=max(values)/1000))
    with (folder/"trace.log").open("w") as f:
        for i, us in enumerate([19000, 21000, 120000, 18000, 22000]):
            f.write(f"INFO bunt_gpu::frame_trace: frame trace frame={500+i} interval_us={us} "
                    "skipped=0 prepare_us=450 gpu_wait_us=100 pipeline_max_us=3000 draws=42 "
                    "shader_misses=1 pending=3 storage_us=0 residency_us=0 non_ok=0\n")


class Check(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.bundle, self.short, self.full = (Path(work.name)/x for x in ("plan", "short", "full"))
        fixture(self.bundle, self.short)
        fixture(self.bundle, self.full, True)
        self.trace = self.short/"trace.log"

    def report(self):
        return window.diagnose(self.bundle, self.short, trace=self.trace)

    def test_find_hitch_in_either_run(self):
        a = self.report()
        b = window.diagnose(self.bundle, self.full, full=True)
        self.assertEqual(a["route_blake3"], CITY)
        self.assertEqual(b["route_blake3"], FULL)
        for doc in (a, b):
            self.assertEqual(doc["zone"], "city")
            self.assertEqual(doc["windows_of_60"], doc["intervals"] - 59)
            self.assertEqual(doc["windows_over_one_second"], doc["windows_of_60"])
            self.assertEqual(doc["over_60hz_budget"], doc["intervals"])
            self.assertEqual(len(doc["top"]), 5)
            top = doc["top"][0]
            self.assertEqual(top["present_us"], 120000)
            self.assertEqual(top["approx_source_m"], 744.8)
            self.assertEqual(top["context_us"], [19000, 21000, 120000, 18000, 22000])
            self.assertEqual(top["row_telemetry"]["shader_misses"], 1)
            self.assertIsNone(top["row_telemetry"]["card_busy_pct"])
            self.assertEqual(top["row_telemetry"]["gpu_wait_ms"], 4.25)
            self.assertEqual(doc["excluded_boundary_max_us"], 500000)
            self.assertNotIn("redacted-label", json.dumps(doc, allow_nan=False))
        self.assertEqual(a["top"][0]["trace_candidate"]["frame"], 502)
        self.assertEqual(b["top"][0]["trace_status"], "not_supplied")

    def test_full_drive_presets(self):
        for name, distances in route.PRESETS.items():
            plan, text = route.build(*distances)
            (self.bundle/"route.txt").write_bytes(text.encode())
            (self.bundle/"manifest.json").write_text(json.dumps(plan))
            report = window.diagnose(self.bundle, self.full, full=True)
            self.assertEqual(report["zone"], name)
            self.assertEqual(report["core_lap_s"], [d/20 for d in distances[:2]])
            self.assertEqual(report["top"][0]["present_us"], 120000 if name == "city" else 20000)

    def test_redirected_ansi_trace(self):
        raw = self.trace.read_text()
        dim = "\x1b[3minterval_us\x1b[0m\x1b[2m=\x1b[0m"
        self.trace.write_bytes(raw.replace("interval_us=", dim).encode("utf-16"))
        self.assertEqual(self.report()["top"][0]["trace_candidate"]["frame"], 502)

    def test_missing_telemetry_and_clock_drift(self):
        f = self.short/"perf.csv"
        raw = f.read_text().replace(",8200,", ",0,")
        f.write_text(raw)
        self.assertIsNone(self.report()["top"][0]["row_telemetry"]["vram_used_mb"])
        lines = raw.splitlines()
        for i in range(2, 6):
            lines[i] = lines[i].replace("20000 "*3, "20000 ", 1)
        f.write_text("\n".join(lines))
        with self.assertRaisesRegex(ValueError, "clock drift"):
            self.report()

    def test_no_guessing(self):
        raw = self.trace.read_text()
        for txt, expected in ((raw+raw, "ambiguous"), (raw.replace("502", "528"), "trace_gap"),
                              (raw.replace("skipped=0", "skipped=1"), "trace_gap"),
                              (raw.replace("120000", "120001"), "unmatched")):
            self.trace.write_text(txt)
            record = self.report()["top"][0]
            self.assertEqual(record["trace_status"], expected)
            self.assertNotIn("trace_candidate", record)

    def test_manifests(self):
        with self.assertRaises(ValueError):
            window.diagnose(self.bundle, self.full)
        (self.bundle/"route.txt").write_text("changed")
        with self.assertRaises(ValueError):
            self.report()

    def test_lap(self):
        f = self.short/"tp-log.txt"
        raw = f.read_text()
        for word in ("speed=20", "mismatches=0", "viewport check pass", "laps=1", "(finished)",
                     "-717.785", "detached camera", "seen 0"):
            f.write_text(raw.replace(word, "bad"))
            with self.subTest(word=word), self.assertRaises(ValueError):
                self.report()
        f.write_text(raw)
        (self.short/"done.txt").write_text("")
        with self.assertRaises(ValueError):
            self.report()

    def test_route_evidence(self):
        path = self.short / "tp-log.txt"
        raw = path.read_text()
        for old, new in ((CITY, "synthetic"), (CITY, ""), (CITY, FULL),
                         ("last_frames=Some((500, 499))", "last_frames=None"),
                         ("FOV 60", "FOV 70"), ("tracked=500", "tracked=440"),
                         ("stalled=false", "stalled=true"), ("1381.7 m in all", "wrong start"),
                         ("viewport check required", "viewport check required route_blake3=x ")):
            path.write_text(raw.replace(old, new))
            with self.subTest(change=new), self.assertRaises(ValueError):
                self.report()
        path.write_text("\n".join(line for line in raw.splitlines()
                                  if not any(v in line for v in ("viewport check", "detached=", "camera v2"))))
        with self.assertRaisesRegex(ValueError, "legacy"):
            self.report()

    def test_newer_engine_csv_and_drive_setup(self):
        f = self.short/"perf.csv"
        old = self.report()
        self.assertEqual((old["window_focus"], old["drive_setup"]), ("not recorded", None))
        header, *rows = f.read_text().splitlines()
        flags = ["1"]*len(rows)

        def write():
            f.write_text("\n".join([header+",window_foreground", *map(",".join, zip(rows, flags))]))

        write()
        new = self.report()
        self.assertEqual(new.pop("window_focus"), "verified")
        for doc in (old, new):
            del doc["sha256"]
        del old["window_focus"]
        self.assertEqual(new, old)
        flags[-1] = "0"  # after the lap
        write()
        self.report()
        for value in ("0", ""):
            flags[40] = value
            write()
            with self.assertRaisesRegex(ValueError, "window focus"):
                self.report()
        flags[40] = "1"
        write()
        log = self.short/"tp-log.txt"
        raw = log.read_text()
        for clock, police in (("frozen", False), ("paused", True)):
            lines = "drive police cleanup before camera clears=1\n" if police else ""
            lines += f"clock 12 0 freeze -> clock: set and {clock}; 12:00:00 at once\n"
            log.write_text(lines + raw)
            self.assertEqual(self.report()["drive_setup"], {"police_cleared": police, "clock": clock})

    def test_pins_bind_exact_bytes(self):
        with patch.dict("sys.modules", {"blake3": None}):
            for name, distances in route.PRESETS.items():
                args = route.build(*distances)[0]["fly_args"]
                self.assertIn(window.expected_digest(args), window.ROUTE_DIGESTS.values())
                with self.subTest(name=name), self.assertRaisesRegex(ValueError, "needs Python blake3"):
                    window.expected_digest(args.replace(" ", "0 ", 1))
        with patch.object(route, "COMMIT", "other"), self.assertRaisesRegex(ValueError, "version"):
            window.expected_digest(args)

    def test_reject_incomplete_or_mixed_csv(self):
        f = self.short/"perf.csv"
        raw = f.read_text()
        lines = raw.splitlines()
        for txt in ("\n".join(lines[:-2]), "\n".join(lines[:7]+lines[8:]),
                    raw.replace("120000 ", "120010 "), raw.replace("NaN", "inf"),
                    raw.replace("1003000", "1002000"), raw.replace(" 120000 ", " 0 ")):
            f.write_text(txt)
            with self.assertRaises(ValueError):
                self.report()
        f.write_text(raw)
        (self.short/"logs").mkdir()
        (self.short/"logs/perf-other.csv").write_text(raw)
        with self.assertRaises(ValueError):
            self.report()


if __name__ == "__main__":
    unittest.main()
