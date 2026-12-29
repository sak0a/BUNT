import hashlib
import json
import math
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import route
import verify_route


class Routes(unittest.TestCase):
    def test_default_reports_outbound_core_and_closed_lap_separately(self):
        plan, text = route.build()
        self.assertEqual(text.splitlines()[1], "-747 1199 4")
        self.assertEqual(plan["point_count"], 3)
        self.assertEqual(plan["route_sha256"], hashlib.sha256(text.encode()).hexdigest())
        self.assertTrue(plan["fly_args"].endswith(" speed=20 up=6 laps=1 loop"))
        self.assertEqual((plan["core_start_s"], plan["core_end_s"]), (5, 35))
        self.assertEqual([p["lap_s"] for p in plan["capture_points"]], [12.5, 20, 27.5])
        self.assertEqual([p["source_m"] for p in plan["capture_points"]], [750, 900, 1050])
        self.assertAlmostEqual(plan["source_lap_s"], 234.93082, places=5)
        self.assertAlmostEqual(plan["lap_s"], 69.08473, places=5)
        self.assertAlmostEqual(plan["length_m"] - plan["closure_m"], 800, places=3)

    def test_presets_keep_the_route_flown_before_the_source_pins_moved(self):
        # Hashes of the bundles made from 703aff4925589195a9a1145e29b9709be2002028. A new value here means
        # that earlier laps cover another path. Never update one to make this pass.
        self.assertEqual({name: route.build(*args)[0]["route_sha256"] for name, args in route.PRESETS.items()}, {
            "city": "2eb5edfc6690ce80c190b6999804dc04848a6d93bcb0d7b15b4e6bdbfbc5889b",
            "quiet": "c31df07cd7f729200566433d19bef119e84bc48e3cb884bd21d316e162365a69",
            "first-use": "2a2cce69c0b0faaaed438759db4edb3d61231d54d2e26c5a95d8e67342e3aecb",
        })
        self.assertEqual(" ".join(route.coordinate(v) for p in route.original()[:-1] for v in p),
                         "-690.2 170.8 3.7 -709.2 514.6 4.1 -747 1199 4 -150 1200 4 -150 -600 4 -650 -600 4")

    def test_straight_cut_includes_midpoint_for_street_parser(self):
        plan, text = route.build(2050, 2300, 40, 60)
        self.assertEqual(plan["core_start_s"], 2)
        self.assertEqual(plan["core_end_s"], 14.5)
        self.assertEqual(len(text.splitlines()), 3)
        self.assertAlmostEqual(plan["closure_m"], 350, places=3)

    def test_bad_windows_or_camera_margins_fail(self):
        corner = route.distances(route.original())[1]
        for args in [
            (float("nan"), 700), (600, math.inf), (-1, 200), (0, 4800), (600, 600),
            (900, 800), (True, 800), (0, 4600), (100, 400, 12, 100), (100, 400, 100, 0),
            (600, 610, 30, 30), (corner + 99.95, 750), (0, 400, 10**400, 100),
        ]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                route.build(*args)

    def test_source_pins_allow_crlf_and_reject_camera_drift(self):
        with TemporaryDirectory() as work:
            base = Path(work)
            for name in route.PINS:
                path = base / name
                path.parent.mkdir(exist_ok=True)
                path.write_bytes(route.source(name).replace("\n", "\r\n").encode())
            expected = route.build()
            with patch.object(route, "SOURCE", base):
                self.assertEqual(route.build(), expected)
                (base / "benchfly/camera.rs").write_text("changed")
                with self.assertRaisesRegex(ValueError, "camera.rs changed"):
                    route.build()

    def test_cli_writes_new_bundle_and_refuses_overwrite_or_tampering(self):
        with TemporaryDirectory() as work:
            out = Path(work) / "probe with spaces"
            args = [sys.executable, "-B", route.__file__, out, "--start-m", "500"]
            subprocess.run(args, check=True, capture_output=True)
            plan, text = route.build(start_m=500)
            self.assertEqual(json.loads((out / "manifest.json").read_bytes()), plan)
            self.assertEqual((out / "route.txt").read_bytes(), text.encode())
            (out / "route.txt").write_bytes(b"keep")
            self.assertNotEqual(subprocess.run(args, capture_output=True).returncode, 0)
            with self.assertRaisesRegex(ValueError, "bundle"):
                verify_route.verify(out)
            self.assertEqual((out / "route.txt").read_bytes(), b"keep")

    def test_real_parser_log_and_pose_on_corner_straight_and_wrapped_margins(self):
        with TemporaryDirectory() as work:
            checker = verify_route.compile_checker(work)
            for args in [*route.PRESETS.values(), (2050, 2300, 40, 60), (0, 250), (4500, 4698), (600, 1200, 13, 13)]:
                with self.subTest(args=args):
                    plan, text = route.build(*args)
                    self.assertIn("poses checked", verify_route.check(checker, plan, text))
            plan, text = route.build()
            with self.assertRaisesRegex(ValueError, "street_points rejected"):
                verify_route.check(checker, plan, text + "NaN 0 0\n")
            with self.assertRaisesRegex(ValueError, "Rust route verification failed"):
                verify_route.check(checker, dict(plan, fly_args="wrong"), text)


if __name__ == "__main__":
    unittest.main()
