import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest

import probe
import screen

PAIR = probe.pairs()[0]
VERTEX = "vertex 1111111111111111"


def stock(rows, total, q=0):
    return ", ".join(rows)+f" queue={q} draw={total} barrier=0 layer=0 start=0 title=0 other=0"


def sample(i):
    return (f"1970-01-01T00:00:{6+i*5:02}.000Z INFO jaxe_gpu::cardzones: "
            f"{screen.PROBE}{i} 1000 0 100 30 40 30 0")


def log():
    return "\n".join(sample(i) for i in range(6))


class Screen(unittest.TestCase):
    def test_bounds(self):
        rows = [f"draws: {PAIR} 4.000", f"draws: {VERTEX} 3.000",
                "list start, before a draw or dispatch 2.000"]
        self.assertEqual(screen.bounds(stock(rows, 7)), (7, 3.9995, 4.0005))
        self.assertIsNone(screen.bounds(stock(rows, 7, 1)))
        rows.append("draws: mesh 0011223344556677 + pixel 0011223344556677-quad-mask 1.000")
        self.assertEqual(screen.bounds(stock(rows, 8))[1], 3.9995)

    def test_censored(self):
        rows = [f"draws: {PAIR} 4.000", f"draws: {VERTEX} 3.000"]
        rows += [f"layer: other{i} 0.100" for i in range(8)]
        t, low, high = screen.bounds(stock(rows, 10))
        self.assertEqual((t, low), (10, 3.9995))
        self.assertAlmostEqual(high, 4.0005+14*.1005)
        self.assertAlmostEqual(screen.bounds(stock(rows, 7.5))[2], 4.5005)
        rows = [f"layer: other{i} 0.100" for i in range(10)]
        self.assertEqual(screen.bounds(stock(rows, 1)), (1, 0, 1))

    def test_reject(self):
        for bad in (stock([f"draws: {PAIR} 4.000"], 6), stock([f"draws: {PAIR} 4.000"], 3),
                    stock(["draws: alias 1.000"], 1), stock(["q 2.000", "q 1.000"], 0),
                    stock(["q 1.000", "z 2.000"], 0), stock(["q 1.000"], "nan")):
            with self.assertRaises(ValueError):
                screen.bounds(bad)

    def test_incomplete(self):
        for old, new in (("2 1000", "0 1000"), ("3 1000", "3 2000"),
                         ("0 1000 0", "0 1000 7"), ("2 1000 0", "2 1000 1"),
                         ("40 30 0", "40 25 5"), ("100 30", "99 30"),
                         ("00:00:11", "00:00:09"), ("00:00:11", "00:00:06")):
            with self.assertRaises(ValueError, msg=old):
                screen.analyze(log().replace(old, new), 5000, 35000)
        with self.assertRaises(ValueError):
            screen.analyze(log(), 19000, 35000)

    def test_whole_buckets(self):
        result = screen.analyze(log().replace("0 1000 0 100 30 40 30 0", "0 1000 0 100 0 0 100 0"),
                                5000, 35000)
        self.assertEqual(result["pair_share_pct"], [30, 30])
        self.assertEqual(result["intervals"], 5)
        self.assertEqual(result["draw_ticks"], 500)

    def test_complete_run(self):
        with TemporaryDirectory() as work:
            folder = Path(work)
            data = "\n".join(["a"*64, "run test", "JAXE_DRIVE_BENCH=1", "JAXE_PERF_LOG=1",
                              "JAXE_DRIVE_LAPS=1", "JAXE_DRIVE_DIR=T", r"JAXE_DRIVE_DONE=T\done.txt"])
            (folder/"profile.txt").write_text(data)
            (folder/"done.txt").write_text("drive benchmark done")
            (folder/"tp-log.txt").write_text("\n".join([
                "route: 3 points, 1381.7 m a lap, 1 laps, speed=20, up 6 m", "viewport check pass ok",
                "fly "+screen.ROUTES["city"][0]+" speed=20 up=6 laps=1 loop -> fly: detached camera from start",
                "detached=true camera mismatches=0", "lap 1 start unix=0", "lap 1 end unix=69.085 (finished)",
                "fly deaths/respawns seen 0", "fly: finished: ok"]))
            path = folder/"stdout.log"
            path.write_text(log(), encoding="utf-16")
            result = screen.read(folder, "city", True)
            self.assertEqual(result["pair_ticks"], 150)
            self.assertEqual(len(result["hashes"]), 4)
            for segment, short in (("quiet", True), ("city", False)):
                with self.assertRaises(ValueError):
                    screen.read(folder, segment, short)
            rows = stock([f"draws: {PAIR} 2.000", f"draws: {VERTEX} 2.000"], 4)
            path.write_text("\n".join(sample(i).split(screen.PROBE)[0]+screen.STOCK+rows for i in range(6)))
            result = screen.read(folder, "city", True)
            self.assertEqual(result["source"], "stock")
            self.assertAlmostEqual(result["pair_share_pct"][0], 49.9875)
            for extra in ("JAXE_CARD_TIMES=1", "JAXE_SHADER_NAMES=x", "JAXE_DRIVE_STEP=1"):
                (folder/"profile.txt").write_text(data+"\n"+extra)
                with self.assertRaises(ValueError):
                    screen.read(folder, "city", True)

    def test_rust_consumer(self):
        src = probe.stock()
        helper = probe.helper()
        self.assertIn(helper, probe.patched())
        code = ("use std::borrow::Cow;\nstruct Mark { name: Cow<'static, str> }\n"
                + src[src.rindex("#[derive", 0, src.index("struct Sum {")):
                      src.index("/// [`Sum`]s by mark name")]
                + src[src.index("const DRAWS:"):].splitlines()[0] + "\n"
                + src[src.index("fn add_stretches("):src.index("#[test]\nfn polaris_stretches")]
                + helper + r'''
fn main() {
    let mut sums = std::collections::HashMap::new();
    let mut names: Vec<_> = (0..11).map(|i| format!("layer: other {i}")).collect();
    names.extend(["draws: @PAIR@", "draws: @PAIR@", "draws: mesh 1",
                  "draws: vertex 2", "draws: unexpected", "draws"].map(str::to_string));
    let marks = names.into_iter().map(|name| Mark { name: Cow::Owned(name) }).collect::<Vec<_>>();
    let mut stamps = (0..=11).map(|i| i*100).collect::<Vec<u64>>();
    stamps.extend([1102, 1105, 1112, 1123, 1136, 1250]);
    add_stretches(&mut sums, &marks, &stamps);
    assert_eq!(mesh_screen(&sums), [5,7,11,13]);
}
'''.replace("@PAIR@", PAIR))
        with TemporaryDirectory() as work:
            file = Path(work)/"consumer.rs"
            file.write_text(code, encoding="utf-8")
            exe = file.with_suffix(".exe" if os.name == "nt" else "")
            subprocess.run(["rustc", "--edition=2024", "-Dwarnings", file, "-o", exe], check=True)
            subprocess.run([exe], check=True)


if __name__ == "__main__":
    unittest.main()
