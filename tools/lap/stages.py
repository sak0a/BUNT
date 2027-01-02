"""What our submitting thread had more of in the long frames, summed by stage, from a log that is there already.

usage: python3 stages.py <repo>/tools <engine log> [least ms, 25]
Each figure is the time over the median of the usual frames beside it, summed, where it was more. The parts of a stage
lie inside it. `making_us` is of all threads. Then, for each kind of thread, its time without a processor in the long
frames, by how many processors were idle meanwhile: with one or more idle it did not wait for a processor but for a lock
or for Windows, with none somebody had it, and `reads`, `recording` and `polling` are how many threads did that. The last
lines are the means of the sends of textures, by part.
"""
import re
import sys
from pathlib import Path
from statistics import median

sys.path.insert(0, sys.argv[1])
import long_frames as lf  # noqa: E402

PARTS = ("sweep_views_us", "sweep_rest_us", "sweep_pools_us", "waiting_views_us", "returned_us", "order_us",
         "objects_us", "shadows_us", "lingers_us", "making_us")
text = lf.decode(Path(sys.argv[2]).read_bytes())
least = float(sys.argv[3]) * 1000 if len(sys.argv) > 3 else 25_000
rows = lf.read(text)
listed = [f for f in lf.long_frames(rows, least) if f["usual"]]
ours = [f for f in listed if "path" in f["usual"] and (way := lf.longer(f["row"], f["usual"])) and way[0][1] == "bunt_submit"]
for name, some in (("all long frames", listed), ("those bunt_submit held", ours)):
    print(f"{name}: {len(some)}")
    sums = []
    for key in [f"stage {s}" for s in lf.STAGES] + list(PARTS):
        over = [f["row"][key] - f["usual"][key] for f in some if key in f["row"] and key in f["usual"]]
        over = [us / 1000 for us in over if us > 0]
        if over and sum(over) >= 1:
            sums.append((sum(over), key, len(over), max(over), median(over)))
    for total, key, n, most, mid in sorted(sums, reverse=True):
        print(f"  {key.removeprefix('stage '):<18} {total:8.1f} ms more in {n:3}, median {mid:5.2f}, most {most:5.1f}")
off = {}
for f in listed:
    for run in f["row"].get("ran", ()):
        if "on_ms" not in run or "idle" not in run:
            continue
        gone = run["ms"] - run["on_ms"] - max(0, run["waited_ms"] - run["polled_ms"])
        if gone > 0.1:
            who = re.sub(r" phase .*", "", run["who"])
            off.setdefault((who, "a processor idle" if run["idle"] >= 1 else "none idle"), []).append((gone, run))
print("without a processor:")
for (who, how), some in sorted(off.items(), key=lambda g: -sum(x[0] for x in g[1]))[:12]:
    total = sum(x[0] for x in some)
    mean = lambda key: sum(x[0] * x[1].get(key, 0) for x in some) / total  # noqa: E731
    print(f"  {who:<22} {how:<17} {total:7.1f} ms in {len(some):3} runs; idle {mean('idle'):.1f}, reads {mean('reads'):.1f}, "
          f"recording {mean('recording'):.1f}, polling {mean('polling'):.1f}, priority {mean('priority'):.0f}")
parts = [[float(x) for x in m] for m in re.findall(
    r"tex\(mips ([\d.]+) take ([\d.]+) drain ([\d.]+) slots ([\d.]+)\)", lf.ANSI.sub("", text))]
if parts:
    for i, name in enumerate(("mips", "take", "drain", "slots")):
        each = sorted(p[i] for p in parts)
        print(f"  textures, {name:<6} ms a frame: median {median(each):.2f}, busiest window {each[-1]:.2f}")
