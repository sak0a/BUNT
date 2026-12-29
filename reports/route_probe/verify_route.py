"""Verify a route bundle against BUNT's pinned Rust parser and detached camera."""

import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

import route


def item(text, prefix, end="\n}"):
    begin = text.index(prefix)
    return text[begin:text.index(end, begin) + len(end)]


def compile_checker(directory):
    """Extract only pure geometry, parsing and logging code from the pinned files."""
    fly = route.source("benchfly.rs")
    camera = route.source("benchfly/camera.rs")
    pieces = [
        "#![allow(dead_code)]\nuse std::time::Duration;",
        item(fly, "const ROUTE:", "\n];"),
        item(fly, "const XY_MOST:", ";"),
        item(fly, "const Z_MOST:", ";"),
        *(item(fly, "fn " + name + "(") for name in
          ("distance", "in_world", "street_points", "xyz", "dot", "yaw_rows")),
        item(fly, "struct Route {"),
        item(fly, "struct Checkpoint {"),
        item(fly, "impl Route {"),
        item(camera, "const FOV:", ";"),
        item(camera, "const PITCH:", ";"),
        item(camera, "type Point =", ";\n"),
        item(camera, "struct Pose {"),
        item(camera, "impl Pose {"),
        CHECKER,
    ]
    path = Path(directory) / "check.rs"
    path.write_text("\n".join(pieces), encoding="utf-8")
    subprocess.run(["rustc", "--edition=2024", "-Dwarnings", path, "--out-dir", directory], check=True)
    return path.with_suffix("")


CHECKER = r"""
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let number = |i: usize| args[i].parse::<f64>().unwrap();
    let (start, end, approach, length) = (number(1), number(2), number(3), number(4));
    let text = std::io::read_to_string(std::io::stdin()).unwrap();
    let points = street_points(&text).expect("street_points rejected the generated route");
    let pts = points.iter().map(|p| xyz(*p)).collect::<Vec<_>>().join(" ");
    assert_eq!(format!("{pts} speed=20 up=6 laps=1 loop"), args[5]);
    let full = Route::new(&ROUTE, true).unwrap();
    let short = Route::new(&points, true).unwrap();
    assert!((short.length - length).abs() < 1e-7);
    let steps = ((end - start) * 4.0).ceil() as usize;
    let mut samples: Vec<_> = (0..=steps)
        .map(|i| (end - start) * i as f64 / steps as f64)
        .collect();
    for corner in &full.along {
        for offset in [-12.0, -6.0, 0.0, 6.0, 12.0] {
            let d = corner + offset - start;
            if (0.0..=end - start).contains(&d) {
                samples.push(d);
            }
        }
    }
    let mut pos_error = 0.0f32;
    let mut axis_error = 0.0f32;
    for d in &samples {
        let a = Pose::at(&full, start + d, 6.0);
        let b = Pose::at(&short, approach + d, 6.0);
        pos_error = pos_error.max(distance(a.position, b.position));
        for (u, v) in [(a.right, b.right), (a.forward, b.forward), (a.up, b.up)] {
            axis_error = axis_error.max(distance(u, v));
        }
        assert!(a.accepts(b.position, b.forward, FOV));
    }
    assert!(pos_error < 0.001 && axis_error < 0.0001);
    println!("{} poses checked, max position error {pos_error:.7} m, max axis delta {axis_error:.7}",
             samples.len());
}
"""


def check(executable, plan, text):
    args = [str(plan[k]) for k in ("start_m", "end_m", "approach_m", "length_m", "fly_args")]
    result = subprocess.run([executable, *args], input=text, capture_output=True, text=True)
    if result.returncode:
        raise ValueError(f"Rust route verification failed. {result.stderr.strip()}")
    return result.stdout.strip()


def verify(directory):
    plan = json.loads((directory / "manifest.json").read_bytes())
    text = (directory / "route.txt").read_bytes()
    expected, xyz = route.build(*(plan[k] for k in ("start_m", "end_m", "approach_m", "departure_m")))
    if plan != expected or text != xyz.encode("ascii"):
        raise ValueError("bundle does not match the pinned route compiler")
    with TemporaryDirectory() as work:
        return check(compile_checker(work), plan, xyz)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    try:
        print(verify(args.directory))
    except (OSError, KeyError, TypeError, ValueError, subprocess.CalledProcessError) as err:
        parser.error(str(err))


if __name__ == "__main__":
    main()
