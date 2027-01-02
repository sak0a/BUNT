"""Read laps recorded with BUNT_TURNS and say what the feature gives a frame, or that it cannot be told.

    python -B turns.py RUN [RUN ...]             laps with one feature by turns (several laps are pooled)
    python -B turns.py --placebo RUN [RUN ...]   any clean lap: what would turns have found with nothing switched?

A run folder is the one compare.py takes. See docs/turns.md. Reads only, never launches or uploads.

How it judges. Four turns are a block, A B B A or B A A B, and the engine draws the order of each block by
lot. A block gives one number: its two B turns less its two A turns. Whatever else happens on the route (a
heavier street, heat, a rhythm of the streaming) is as likely to count for A as for B, so without an effect
these numbers lie evenly around zero whatever the frames before them did. The interval is read off the means
of random halves of the blocks (Hartigan's typical values, the sign-flip test turned round). It takes no
assumption about how frames follow one another.
"""

import argparse
import csv
import importlib.util
import io
import json
import math
import random
import re
import sys
from pathlib import Path

spec = importlib.util.spec_from_file_location("bunt_compare", Path(__file__).with_name("compare.py"))
compare = importlib.util.module_from_spec(spec)
spec.loader.exec_module(compare)
require = compare.require

EXIT = {"FASTER": 0, "SAME_CLEAN": 0, "SLOWER": 1, "INVALID": 2, "NOT_RESOLVED": 3, "REVIEW": 3}
# Each question may find a difference where there is none: the frame time in 2 laps of 100, the slow frames in 1 of
# 200. FASTER also has to hold with every stall counted (one-sided, 95 %).
FRAME, SLOWEST, CHECK = 0.98, 0.995, 0.99
STALLS = 0.90
# B clearly has more stalls: this many errors one-sided asks for a review, SLOWEST decides.
CLEARLY = 0.95
# Errors at which what A turns pay straight after B counts as found (one-sided, 97.5 %), and by which B has to be
# quicker once it is charged with that (one-sided, 90 %).
OWED, CHARGED = 1.96, 1.28
BLOCK = 4
LEAST_BLOCKS = 16
DRAWS = 3000
SLOW = (25_000, 33_333, 50_000)
NAMES = {"typical_ms": "frame time", "mean_ms": "with all stalls", "p95_ms": "p95", "p99_ms": "p99"}
SAID = {-1: "less", 0: "not resolved", 1: "more"}


class Frame:
    """An interval between presents, with the turn it lies in (None ahead of the first one)."""

    __slots__ = ("us", "turn", "on", "guard", "asked", "acted", "draws")

    def __init__(self, us, turn=None, on=False, guard=False, asked=False, acted=False, draws=0):
        self.us, self.turn, self.on, self.guard = us, turn, on, guard
        self.asked, self.acted, self.draws = asked, acted, draws


# ---------------------------------------------------------------------------------------------------------
# What the engine wrote (crates/bunt-gpu/src/turns.rs).

COLUMNS = ("turn_plan", "turn", "turn_draws")
PLAN = re.compile(r"feature=([a-z-]+) frames=(\d+) guard=(\d+) offset=(\d+) seed=(\d+) tells=(asked|acted|nothing)")
TOKEN = re.compile(r"(\d+)([ABab])([.+]?)|-")


def read_plan(text):
    match = PLAN.fullmatch(text)
    require(match, "unreadable turn plan")
    feature, *numbers, tells = match.groups()
    frames, guard, offset, seed = map(int, numbers)
    require(0 < guard < frames, "turn plan without counted frames")
    return dict(feature=feature, frames=frames, guard=guard, offset=offset, seed=seed, tells=tells)


def read_row(row):
    """The frames of one CSV row. Every interval needs its turn."""
    times = [int(x) for x in row["present_us"].split()]
    tokens, draws = row["turn"].split(), row["turn_draws"].split()
    require(len(tokens) == len(times) == len(draws), "the turns of a row do not fit its frames")
    frames = []
    for us, token, drawn in zip(times, tokens, draws):
        match = TOKEN.fullmatch(token)
        require(match, "unreadable turn")
        if match[1] is None:
            frames.append(Frame(us, draws=int(drawn)))
        else:
            frames.append(Frame(us, int(match[1]), match[2] in "Bb", match[2] in "ab",
                                match[3] != "", match[3] == "+", int(drawn)))
    return frames


def read_frames(text, start, end):
    """The plan and the frames of the complete scored rows: those compare.py scores."""
    rows = csv.DictReader(io.StringIO(text), strict=True)
    require(set(COLUMNS) <= set(rows.fieldnames or ()),
            "no turns in this CSV: needs a bench build, BUNT_PERF_LOG=1 and BUNT_TURNS")
    plan, frames, previous = None, [], None
    for row in rows:
        now = int(row["unix_ms"])
        if previous is not None and previous >= start + 5000 and now <= end:
            require(plan in (None, row["turn_plan"]), "the turn plan changed within the lap")
            plan = row["turn_plan"]
            frames.extend(read_row(row))
        previous = now
    require(plan is not None, "no complete row in the lap")
    return read_plan(plan), frames


# ---------------------------------------------------------------------------------------------------------
# Blocks of turns.


def turns_of(frames, plan):
    """The complete turns by number, each as (on, its counted frames, all of them), checked against the plan."""
    turns, at = {}, 0
    while at < len(frames):
        turn, end = frames[at].turn, at
        while end < len(frames) and frames[end].turn == turn:
            end += 1
        part = frames[at:end]
        cut = at == 0 or end == len(frames)
        require(turn is None or turn not in turns, "a turn comes twice")
        if turn is not None:
            require(len(part) == plan["frames"] or (cut and len(part) < plan["frames"]),
                    "a turn is longer or shorter than the plan says")
            require(len({f.on for f in part}) == 1, "the state changes within a turn")
            if len(part) == plan["frames"]:
                require([f.guard for f in part] == [i < plan["guard"] for i in range(len(part))],
                        "guard frames are not where the plan has them")
                turns[turn] = (part[0].on, part[plan["guard"]:], part)
        at = end
    return turns


def blocks_of(turns):
    """The blocks whose four turns are all there: lists of (on, counted frames, all frames)."""
    blocks = []
    for first in sorted(t for t in turns if t % BLOCK == 0):
        block = [turns.get(first + i) for i in range(BLOCK)]
        if None in block:
            continue
        order = [on for on, *_ in block]
        require(order[0] == order[3] != order[1] == order[2], "a block is neither A B B A nor B A A B")
        blocks.append(block)
    return blocks


def mean(values):
    return sum(values) / len(values)


def summed(block, value, which=1):
    """Block contrast: mean of the two B turns less that of the two A turns. `which`: 1 counted frames, 2 all."""
    return sum((1 if turn[0] else -1) * mean([value(f) for f in turn[which]]) for turn in block) / 2


def settling(block, value):
    """Twice what the first half of a turn just switched lags behind its second half.

    An effect that needs time to come or go shows here with the sign opposite to the effect.
    """
    total = 0
    for j in (1, 3):
        on, frames, _ = block[j]
        half = len(frames) // 2
        early, late = mean([value(f) for f in frames[:half]]), mean([value(f) for f in frames[half:]])
        total += (1 if on else -1) * (early - late)
    return total


def lasting(block, value):
    """What the second of two equal turns adds to the first. The sign of the effect: it was not all there."""
    on = block[1][0]
    first, second = (mean([value(f) for f in block[j][1]]) for j in (1, 2))
    return (1 if on else -1) * (second - first)


def owed(laps):
    """What B gives a frame if it is charged with what A pays for it.

    Work that B only puts off makes B quick and the A turns after it slow, and their difference looks like a gain
    twice over. A turns straight after two of B then pay more than those after one, and those after another A turn
    pay nothing. So the turns, guard frames included, are set out as: the block's level, B, and for A the number of
    B turns just before it, paid in the first turn after them or spread over all up to the next B. Least squares
    within blocks, errors by block. For each of the two ways: B charged with the debt, its error, the debt, its error.
    """
    rows = []
    for lap in laps:
        states = [turn[0] for block in lap for turn in block]
        first, spread_out, before, at = [0] * len(states), [0] * len(states), 0, 0
        while at < len(states):
            end = at
            while end < len(states) and states[end] == states[at]:
                end += 1
            if states[at]:
                before = end - at
            else:
                first[at] = before
                spread_out[at:end] = [before / (end - at)] * (end - at)
            at = end
        # (No limit: the whole debt may be paid in one frame.)
        times = [mean([f.us for f in turn[2]]) for block in lap for turn in block]
        # (What stood before the lap's first block is not known.)
        for at in range(BLOCK, len(states), BLOCK):
            part = slice(at, at + BLOCK)
            rows.append([times[part], [float(s) for s in states[part]], first[part], spread_out[part]])
    level = [[[v - mean(column) for v in column] for column in row] for row in rows]
    found = []
    for way in (2, 3):
        ss, sd, dd, sy, dy = (sum(a * b for row in level for a, b in zip(row[i], row[j]))
                              for i, j in ((1, 1), (1, way), (way, way), (1, 0), (way, 0)))
        size = ss * dd - sd * sd
        on, debt = (dd * sy - sd * dy) / size, (ss * dy - sd * sy) / size
        both = alone = 0
        for row in level:
            left = [y - on * s - debt * d for y, s, d in zip(row[0], row[1], row[way])]
            sl, dl = (sum(a * b for a, b in zip(row[i], left)) for i in (1, way))
            of_on, of_debt = (dd * sl - sd * dl) / size, (ss * dl - sd * sl) / size
            both += (of_on + of_debt) ** 2
            alone += of_debt ** 2
        few = len(rows) / (len(rows) - 2)
        found.append((on + debt, math.sqrt(both * few), debt, math.sqrt(alone * few)))
    return found


# ---------------------------------------------------------------------------------------------------------
# Intervals.


def interval(values, level, rng, draws=DRAWS):
    """Where the middle of values lying evenly around it can be: the means of random halves of them."""
    n = len(values)
    means = []
    while len(means) < draws:
        bits = rng.getrandbits(n)
        if bits:
            means.append(sum(v for i, v in enumerate(values) if bits >> i & 1) / bits.bit_count())
    means.sort()
    cut = int((1 - level) / 2 * draws)
    return means[cut], means[draws - 1 - cut]


def spread(values):
    """Standard error of their mean."""
    middle = mean(values)
    return math.sqrt(sum((v - middle) ** 2 for v in values) / (len(values) - 1) / len(values))


def tail(blocks, share, level, rng, draws=DRAWS):
    """B less A of the interval that `share` of all frames stay under, and its range over redrawn blocks."""
    sides = []
    for side in (False, True):
        slowest = sorted(((f.us, b) for b, block in enumerate(blocks) for on, frames, _ in block if on == side
                          for f in frames), reverse=True)
        sides.append(slowest)
    count = len(sides[0])
    # The nearest rank: the value with this many frames above it.
    above = count - math.ceil(share * count)

    def at(slowest, weights):
        seen = 0
        for us, block in slowest:
            seen += weights[block]
            if seen > above:
                return us
        return slowest[-1][0]

    once = [1] * len(blocks)
    low, high = (at(s, once) for s in sides)
    redrawn = []
    for _ in range(draws):
        weights = [0] * len(blocks)
        for b in rng.choices(range(len(blocks)), k=len(blocks)):
            weights[b] += 1
        redrawn.append(at(sides[1], weights) - at(sides[0], weights))
    redrawn.sort()
    cut = int((1 - level) / 2 * draws)
    return low, high, (redrawn[cut], redrawn[draws - 1 - cut])


def clipped(blocks, share=0.99):
    """The interval that a hundredth of a lap's counted frames go over: a stall counts as this much."""
    ordered = sorted(f.us for block in blocks for _, frames, _ in block for f in frames)
    return ordered[math.ceil(share * len(ordered)) - 1]


def resolved(low, high):
    """-1: B is below A. 1: above. 0: not told."""
    return -1 if high < 0 else 1 if low > 0 else 0


def judge(laps, *, draws=DRAWS, checks=True):
    """What the blocks of the laps say. `laps`: a list of blocks for each."""
    rng = random.Random(1)
    blocks = [block for lap in laps for block in lap]
    require(len(blocks) >= LEAST_BLOCKS,
            f"{len(blocks)} complete blocks of four turns, {LEAST_BLOCKS} needed: shorter turns or another lap")
    cuts = [clipped(lap) for lap in laps]
    typical = [summed(block, lambda f, cut=cut: min(f.us, cut)) for lap, cut in zip(laps, cuts) for block in lap]
    plain = [summed(block, lambda f: f.us) for block in blocks]
    result = {}
    for name, values, level, cap in (("typical_ms", typical, FRAME, cuts), ("mean_ms", plain, FRAME, None)):
        a = mean([min(f.us, cuts[i]) if cap else f.us
                  for i, lap in enumerate(laps) for block in lap for on, frames, _ in block if not on for f in frames])
        low, high = interval(values, level, rng, draws)
        result[name] = dict(a=a / 1000, b_minus_a=mean(values) / 1000, low=low / 1000, high=high / 1000,
                            level=level, error=spread(values) / 1000, resolved=resolved(low, high))
    if not checks:
        return result
    result["mean_ms"]["quicker"] = interval(plain, STALLS, rng, draws)[1] < 0
    # Guard frames too: what a switch costs is paid there.
    result["every_ms"] = mean([summed(block, lambda f: f.us, 2) for block in blocks]) / 1000
    ways = owed(laps)
    charged, error, debt, _ = ways[0]
    result["charged"] = dict(b_minus_a=charged / 1000, error=error / 1000, owed=debt / 1000,
                             quicker=charged + CHARGED * error < 0,
                             found=any(debt > OWED * error for *_, debt, error in ways))
    over = [summed(block, lambda f, cut=cut: 1000 * (f.us > cut)) for lap, cut in zip(laps, cuts) for block in lap]
    low, high = interval(over, SLOWEST, rng, draws)
    result["slowest"] = dict(over_ms=mean(cuts) / 1000, b_minus_a=mean(over), low=low, high=high, level=SLOWEST,
                             resolved=resolved(low, high),
                             a=mean([1000 * (f.us > cuts[i]) for i, lap in enumerate(laps) for block in lap
                                     for on, frames, _ in block if not on for f in frames]))
    for name, share in (("p95_ms", 0.95), ("p99_ms", 0.99)):
        a, b, (low, high) = tail(blocks, share, FRAME, rng, draws)
        result[name] = dict(a=a / 1000, b_minus_a=(b - a) / 1000, low=low / 1000, high=high / 1000, level=FRAME)
    for name, how in (("settling", settling), ("lasting", lasting)):
        values = [how(block, lambda f, cut=cut: min(f.us, cut)) for lap, cut in zip(laps, cuts) for block in lap]
        low, high = interval(values, CHECK, rng, draws)
        result[name] = dict(ms=mean(values) / 1000, low=low / 1000, high=high / 1000, resolved=resolved(low, high))
    drawn = [summed(block, lambda f: f.draws) for block in blocks]
    low, high = interval(drawn, CHECK, rng, draws)
    result["draws"] = dict(a=mean([f.draws for block in blocks for on, frames, _ in block if not on for f in frames]),
                           b_minus_a=mean(drawn), low=low, high=high, resolved=resolved(low, high))
    counted = {side: [f for block in blocks for on, frames, _ in block if on == side for f in frames]
               for side in (False, True)}
    result["frames"] = {"AB"[side]: len(fs) for side, fs in counted.items()}
    result["slow"] = {f"{limit / 1000:g}": {"AB"[side]: sum(f.us >= limit for f in fs)
                                             for side, fs in counted.items()} for limit in SLOW}
    result["stalls"] = {}
    for limit in SLOW[0], SLOW[-1]:
        more = [summed(block, lambda f: 1000 * (f.us >= limit)) for block in blocks]
        result["stalls"][f"{limit / 1000:g}"] = dict(
            clearly=interval(more, CLEARLY, rng, draws)[0] > 0, resolved=resolved(*interval(more, SLOWEST, rng, draws)))
    result["asked"] = {"AB"[side]: mean([f.asked for f in fs]) for side, fs in counted.items()}
    result["acted"] = {"AB"[side]: mean([f.acted for f in fs]) for side, fs in counted.items()}
    result["blocks"] = len(blocks)
    return result


def decide(found, same=False):
    """The finding, and every reason not to take it as it stands."""
    review = []
    effect, whole, charged = found["typical_ms"], found["mean_ms"], found["charged"]
    stalls = [limit for limit, more in found["stalls"].items() if more["clearly"]]
    if stalls:
        review.append("B has more stalls: " + ", ".join(
            f"{found['slow'][k]['B']} against {found['slow'][k]['A']} frames over {k} ms" for k in stalls))
    slower = (effect["resolved"] > 0 or whole["resolved"] > 0 or found["slowest"]["resolved"] > 0
              or any(more["resolved"] > 0 for more in found["stalls"].values()))
    quicker = effect["resolved"] < 0
    if quicker and not whole["quicker"]:
        review.append(f"without its stalls B is quicker, with them the laps do not show it ({whole['b_minus_a']:+.3f} ms "
                      f"over all counted frames, {whole['low']:+.3f} to {whole['high']:+.3f})")
    if found["settling"]["resolved"] or found["lasting"]["resolved"]:
        review.append("carry-over: a turn still shows the one before it (or what the switch itself costs). "
                      "The effect is not to be trusted. Use more guard frames and longer turns")
    if quicker and found["every_ms"] >= 0:
        review.append(f"with the guard frames B is not quicker ({found['every_ms']:+.3f} ms): the switch costs what "
                      "the turn gives")
    if quicker and charged["found"]:
        review.append("B puts work off: A turns are slower the more turns of B came just before them. Charged with "
                      f"that B gives {charged['b_minus_a']:+.3f} ms. Compare whole laps")
    elif quicker and not charged["quicker"]:
        review.append("the laps cannot tell this from work that B puts off and A pays for. Charged with what A turns "
                      f"take longer straight after B, B gives {charged['b_minus_a']:+.3f} ms, give or take "
                      f"{charged['error']:.3f}. Pool more laps of this feature")
    if found["draws"]["resolved"]:
        review.append(f"B records {found['draws']['b_minus_a']:+.1f} draws a frame: a gain may be a missing draw. "
                      "Compare pictures")
    if same:
        clean = not (slower or quicker or found["slowest"]["resolved"])
        if not clean:
            review.append("the two states are the same and a difference was found: this setup cannot be trusted")
        return ("SAME_CLEAN" if clean else "REVIEW"), review
    if slower:
        return "SLOWER", review
    return ("FASTER" if quicker and whole["quicker"] and not stalls else "REVIEW" if quicker else "NOT_RESOLVED"), review


def answer(finding, review, background=False):
    """The status a script may act on. A lap in the background never clears anything, as in compare.py."""
    return finding if finding == "SLOWER" or not (review or background) else "REVIEW"


# ---------------------------------------------------------------------------------------------------------
# Runs.


def load(folder, tagged=True, background=False):
    """One clean lap: its settings, what compare.py says of it, and its frames. Refuses anything else."""
    kept = []
    config, _, run = compare.load_run(folder, kept, background=background)
    blockers = [b for b in run["blockers"] if not (tagged and b == "BUNT_TURNS")]
    require(not blockers, "; ".join(blockers))
    require("window_focus" in run, "the CSV does not say whether the game was in front")
    setup = run.get("drive_setup")
    require(setup and setup["police_cleared"] and setup["clock"] != "not set",
            "the drive did not record its scene setup (police cleared, clock held)")
    require(config.get("BUNT_FRAME_RATE", "0") == "0" and config.get("BUNT_VSYNC", "0") == "0",
            "a frame limit or VSync evens the two states out")
    cli = (folder / "profile.txt").is_file()
    place = folder / "logs" if cli and (folder / "logs").is_dir() else folder
    text = compare.read_one(place, "perf*.csv", {})
    if tagged:
        plan, frames = read_frames(text, run["start_ms"], run["end_ms"])
        require([f.us for f in frames] == kept, "the turns do not cover the scored frames")
        asked = config.get("BUNT_TURNS", "").split(",")[0].strip().lower()
        require(asked in ("", "<redacted>", plan["feature"]), "the CSV is of another feature than the settings")
    else:
        plan, frames = None, [Frame(us) for us in kept]
    notes = []
    if "BUNT_FRAME_RATE" not in config:
        notes.append("BUNT_FRAME_RATE is not recorded: check that the lap ran uncapped")
    return config, run, plan, frames, notes


def together(loaded):
    """Laps are pooled only if nothing but the lap differs."""
    first_config, first_run, first_plan = loaded[0][:3]
    for config, run, plan, *_ in loaded[1:]:
        changed = compare.differences(first_config, config)
        require(not changed, "laps differ in " + ", ".join(sorted(changed)))
        for key in ("route_blake3", "drive_setup"):
            require(run.get(key) == first_run.get(key), f"laps differ in {key}")
        if first_plan:
            require(all(plan[k] == first_plan[k] for k in ("feature", "frames", "guard", "tells")),
                    "laps differ in their turns")


def evaluate(folders, background=False):
    loaded = [load(folder, background=background) for folder in folders]
    together(loaded)
    plan = loaded[0][2]
    same = plan["feature"] == "same"
    laps = [blocks_of(turns_of(frames, plan)) for _, _, plan, frames, _ in loaded]
    found = judge(laps)
    review = []
    if not same and plan["tells"] != "nothing":
        require(found["asked"]["B"] or found["acted"]["B"],
                "nothing asked for the feature in any counted frame: its path did not run")
        if plan["tells"] == "acted":
            require(found["acted"]["B"], "the feature was asked for and never did anything: its path did not run")
        if found["asked"]["B"] < 0.5:
            review.append(f"asked for in {found['asked']['B']:.1%} of the frames only: turns cannot judge what is "
                          "rare, compare whole laps")
        if found["acted"]["A"] > 0.02:
            review.append(f"it acted in {found['acted']['A']:.1%} of the A frames: more guard frames are needed")
    finding, reasons = decide(found, same)
    review += reasons
    result = dict(status=answer(finding, review, background), finding=finding, **label(background), feature=plan["feature"], engine=loaded[0][0]["engine"],
                  route_blake3=loaded[0][1]["route_blake3"], turn_frames=plan["frames"], guard_frames=plan["guard"],
                  runs=[dict(run=folder.name, offset=p["offset"], seed=p["seed"], blocks=len(lap),
                             sha256=run["sha256"], fps=run["metrics"]["fps"], h50=run["metrics"]["h50"],
                             dropped_peak=run["metrics"]["dropped_peak"])
                        for folder, (_, run, p, _, _), lap in zip(folders, loaded, laps)],
                  **found, review=review, notes=sorted({n for *_, notes in loaded for n in notes}))
    if len(laps) > 1:
        for entry, lap in zip(result["runs"], laps):
            if len(lap) >= LEAST_BLOCKS:
                alone = judge([lap], checks=False)["typical_ms"]
                entry["typical_ms"] = {k: alone[k] for k in ("b_minus_a", "low", "high")}
    return result


def pretend(frames, length, guard, rng):
    """Give the frames of a lap turns as the engine would, with nothing behind them."""
    offset, orders = rng.randrange(BLOCK * length), {}
    for i, f in enumerate(frames):
        if i < offset:
            f.turn = None
            continue
        f.turn, within = divmod(i - offset, length)
        block, place = divmod(f.turn, BLOCK)
        if block not in orders:
            orders[block] = rng.random() < 0.5
        f.on, f.guard = (place in (1, 2)) != orders[block], within < guard


def label(background):
    return {"focus": "background"} if background else {}


def placebo(folders, lengths, guard, tries=100, background=False):
    """How often, and how far, turns would have been wrong on these laps, for each length of a turn."""
    loaded = [load(folder, tagged=False, background=background) for folder in folders]
    together(loaded)
    rows = []
    for length in lengths:
        require(0 < guard < length, "more guard frames than a turn has")
        rng, said, errors, widths, found, n = random.Random(length), [], [], [], [], 0
        for _ in range(tries):
            laps = []
            for *_, frames, _ in loaded:
                pretend(frames, length, guard, rng)
                laps.append(blocks_of(turns_of(frames, dict(frames=length, guard=guard))))
            result = judge(laps, draws=1000)
            effect = result["typical_ms"]
            said.append(answer(*decide(result)))
            errors.append(effect["error"])
            widths.append((effect["high"] - effect["low"]) / 2)
            found.append(effect["b_minus_a"])
            n = result["blocks"]
        rows.append(dict(turn_frames=length, guard_frames=guard, blocks=n, tries=tries,
                         **{name.lower(): said.count(name) for name in ("FASTER", "SLOWER", "REVIEW")},
                         scatter_ms=math.sqrt(mean([v * v for v in found])), error_ms=mean(errors),
                         half_interval_ms=mean(widths)))
    return dict(status="NOT_RESOLVED", **label(background), placebo=rows, runs=[f.name for f in folders])


# ---------------------------------------------------------------------------------------------------------


def words(result):
    """The result for people."""
    if result["status"] == "INVALID":
        return ["INVALID: " + result["reason"]]
    where = [f"  {compare.BACKGROUND}"] if result.get("focus") == "background" else []
    if "placebo" in result:
        lines = ["Nothing was switched in these laps. Turns laid over them by chance:", *where,
                 f"turn  guard  blocks  half interval  of {result['placebo'][0]['tries']}: FASTER  SLOWER  REVIEW"]
        for r in result["placebo"]:
            lines.append(f"{r['turn_frames']:4d}  {r['guard_frames']:5d}  {r['blocks']:6d}  "
                         f"+-{r['half_interval_ms']:.3f} ms          {r['faster']:6d}  {r['slower']:6d}  {r['review']:6d}")
        return lines + ["One FASTER and two SLOWER of 100 are chance. Take the turn with the smallest interval."]
    lines = [f"{result['status']}: {result['feature']}, {result['blocks']} blocks of {BLOCK} x "
             f"{result['turn_frames']} frames ({result['guard_frames']} of each left out), "
             f"{len(result['runs'])} lap(s)"
             + (f", in the background. Finding under equal conditions: {result['finding']}" if where else "")]
    for key, name in NAMES.items():
        r = result[key]
        lines.append(f"  {name:16s} A {r['a']:7.3f} ms, B {r['b_minus_a']:+.3f} ms "
                     f"({100 * r['level']:g} %: {r['low']:+.3f} to {r['high']:+.3f})"
                     + (f": {SAID[r['resolved']]}" if "resolved" in r else ""))
    lines.append(f"  with the guard frames B {result['every_ms']:+.3f} ms, charged with what A pays after it "
                 f"{result['charged']['b_minus_a']:+.3f} ms")
    r = result["slowest"]
    lines.insert(2, f"  over {r['over_ms']:.1f} ms     A {r['a']:7.1f} of 1000, B {r['b_minus_a']:+.1f} "
                    f"({100 * r['level']:g} %: {r['low']:+.1f} to {r['high']:+.1f}): {SAID[r['resolved']]}")
    effect = result["typical_ms"]
    if not effect["resolved"]:
        # (What four laps of five would have found: 2.33 errors to the end of the interval, 0.84 more.)
        lines.append(f"  An effect under about {3.2 * effect['error']:.3f} ms ({320 * effect['error'] / effect['a']:.1f} %) "
                     "would not have shown.")
    else:
        whole = result["mean_ms"]
        lines.append(f"  With every stall that is {-100 * whole['b_minus_a'] / (whole['a'] + whole['b_minus_a']):+.2f} % "
                     "frames.")
    lines.append(f"  carry-over: within a turn {result['settling']['ms']:+.3f} ms "
                 f"({result['settling']['low']:+.3f} to {result['settling']['high']:+.3f}), from one to the next "
                 f"{result['lasting']['ms']:+.3f} ({result['lasting']['low']:+.3f} to {result['lasting']['high']:+.3f})")
    lines.append(f"  asked for in {result['asked']['A']:.0%} / {result['asked']['B']:.0%} of A / B frames, acted in "
                 f"{result['acted']['A']:.0%} / {result['acted']['B']:.0%}; draws {result['draws']['a']:.0f} "
                 f"{result['draws']['b_minus_a']:+.1f}; frames over "
                 + ", ".join(f"{k} ms: {v['A']} / {v['B']}" for k, v in result["slow"].items()))
    lines += where + [f"  review: {r}" for r in result["review"]] + [f"  note: {n}" for n in result["notes"]]
    return lines


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("runs", nargs="+", type=Path, metavar="RUN")
    parser.add_argument("--placebo", action="store_true", help="lay false turns over laps with nothing switched")
    parser.add_argument("--frames", default="24,32,48,64", help="with --placebo: lengths of a turn to try")
    parser.add_argument("--guard", type=int, default=8, help="with --placebo: frames left out of each turn")
    parser.add_argument("--background", action="store_true",
                        help="every lap ran with the game visible and never in front")
    parser.add_argument("--json", action="store_true", help="everything, for a script")
    args = parser.parse_args()
    try:
        require(len({r.resolve() for r in args.runs}) == len(args.runs), "a run is named twice")
        if args.placebo:
            result = placebo(args.runs, [int(n) for n in args.frames.split(",")], args.guard,
                             background=args.background)
        else:
            result = evaluate(args.runs, args.background)
    except (ValueError, OSError, csv.Error, OverflowError, KeyError) as error:
        result = {"status": "INVALID", "reason": str(error)}
    print(json.dumps(result, indent=2, allow_nan=False) if args.json else "\n".join(words(result)))
    return EXIT[result["status"]]


if __name__ == "__main__":
    sys.exit(main())
