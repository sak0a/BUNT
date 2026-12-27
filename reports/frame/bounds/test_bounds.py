"""The bounds against exposure.py, an exhaustive enumerator, known answers and deliberate bugs.

`test_bounds.py --sweep FIRST LAST` repeats the two random checks for more seeds than the suite uses.
"""
from collections import Counter
from contextlib import redirect_stderr
from copy import deepcopy
from dataclasses import asdict
from datetime import datetime, timezone
from functools import lru_cache
import io
import json
from pathlib import Path
import random
import subprocess
import sys
import tempfile
import types
import unittest

import adapters
import bounds
import facts
import fixtures
import oracle

HERE = Path(__file__).parent
EXPOSURE = adapters.companion("exposure.py")
SCHEDULE = adapters.companion("schedule.py")


def schedules():
    for name, case in SCHEDULE.CASES.items():
        for arm in SCHEDULE.ARMS:
            yield f"{name} {arm}", [asdict(e) for e in SCHEDULE.Plan.for_arm(case, arm).build().by_id.values()]


@lru_cache(None)
def enumerated(seed):
    """One random small timeline: its evidence, the cut, every feasible outcome and the true one."""
    rng = random.Random(seed)
    made = fixtures.withheld(rng)
    if made is None:
        return None
    evidence, items = made
    # One event, or two that lose cost together.
    events = rng.sample(evidence["candidates"], 2 if len(evidence["candidates"]) > 1 and rng.random() < 0.3 else 1)
    percent = rng.choice([100, 100, 10])
    evidence["candidates"] = [{"id": "cut", "events": events}]
    try:
        found, worlds = oracle.Tiny(evidence).outcomes(events, percent, limit=3000)
    except OverflowError:
        return None
    before = fixtures.forward([dict(x) for x in items])
    after = fixtures.forward([dict(x) for x in items], events, percent)
    shown = [x["id"] for x in items if x["lane"] == "present"]
    return evidence, events, percent, found, worlds, tuple(before[p] - after[p] for p in shown)


def expect(got, want, what):
    if got != want:
        raise AssertionError(f"{what}: got {got}, expected {want}")


def moved(b, evidence, percent=100):
    return {(r["present"], r["candidate"]): (*r["earlier"], r["status"])
            for r in b.analyze(evidence, cuts=(percent,))["exposure"]}


# ---- checks shared by the tests and the deliberate bugs. Each takes the module under test ----

def situations(b):
    cases = fixtures.named()

    def one(name, **want):
        got = moved(b, cases[name])
        for key, value in want.items():
            candidate, _, present = key.partition("_at_")
            expect(got[present or "p1", candidate], value, f"{name}, {key}")

    # A six tick job is hidden. A one tick draw is not.
    one("complete", long=(0, 0, "hidden"), draw=(1, 1, "exposed"), comp=(1, 1, "exposed"), final=(1, 1, "exposed"))
    one("missing fence", long=(0, 6, "unknown"), draw=(0, 1, "unknown"), final=(1, 1, "exposed"))
    one("unlisted wait of final", long=(0, 0, "hidden"), comp=(0, 1, "bounded"))
    one("satisfied wait", a=(1, 1, "exposed"), c=(0, 0, "hidden"))
    one("satisfied wait unrecorded", a=(1, 5, "exposed"))
    one("delayed timestamps", comp=(0, 1, "bounded"), draw=(0, 1, "unknown"), long=(0, 0, "hidden"))
    one("unexplained gap", a=(0, 4, "unknown"), b=(2, 2, "exposed"))
    one("gap from a timer", a=(0, 0, "hidden"))
    one("gap from hidden work", a=(4, 4, "exposed"))
    one("unmeasured submission", a=(0, 4, "unknown"), m=(0, 2, "unknown"))
    one("many to one", b_at_p2=(2, 2, "exposed"), b=(0, 0, "hidden"))
    one("frame spill-over", a_at_p2=(6, 6, "exposed"), b=(0, 0, "hidden"))
    one("no identity", a=(0, 4, "unknown"), b=(0, 3, "unknown"), c=(0, 0, "hidden"))
    one("identity claimed but absent", a=(0, 4, "unknown"), c=(0, 4, "unknown"))
    one("display grid", a=(8, 8, "exposed"))
    one("unknown pacing", a=(0, 8, "unknown"))
    one("release before the window", a=(2, 2, "exposed"))
    one("release perhaps before the window", a=(0, 3, "unknown"))
    one("unknown span at one instant", a=(0, 2, "unknown"))
    one("calibration error", c=(0, 0, "hidden"))
    one("cpu wait", a=(3, 3, "exposed"), begin=(0, 0, "hidden"), send=(2, 2, "exposed"))
    one("queue full", a_at_p2=(5, 5, "exposed"))
    # Leaving something out is not knowledge.
    one("release without its time", a=(0, 4, "unknown"))
    one("release that decided", a=(0, 0, "hidden"))
    one("present without its start", a=(0, 4, "unknown"), b=(0, 4, "bounded"))
    one("cpu wait without its target", a=(0, 5, "unknown"))
    one("no latency", a=(0, 0, "hidden"), c=(1, 1, "exposed"))
    one("latency of one tick", a=(0, 4, "unknown"), c=(0, 1, "bounded"))
    one("latency not given", a=(0, 4, "unknown"), c=(0, 1, "bounded"))
    # With every cause on record a late start is no reason for doubt.
    one("late start with every cause on record", a=(4, 4, "exposed"))
    one("release on the CPU clock", a=(3, 3, "exposed"))
    one("release on the queue clock", a=(3, 3, "exposed"))
    one("two fences with equal values", g3=(6, 6, "exposed"), g2=(1, 1, "exposed"))
    one("second fence without its signal", g3=(0, 6, "unknown"))
    one("window start other than zero", a=(4, 4, "exposed"), b=(2, 2, "exposed"))
    one("last cause just before a display step", b=(0, 0, "hidden"), a=(3, 3, "exposed"))
    one("late present on a display grid", b=(0, 2, "unknown"))
    one("previous present next in line", b_at_p2=(1, 1, "exposed"))
    one("work already behind the previous present", b_at_p2=(0, 0, "hidden"))
    one("unclaimed wait on work long done", a=(0, 0, "hidden"))
    one("hidden work after one of two causes", c=(2, 2, "exposed"), a=(0, 0, "hidden"))
    one("present behind unlisted work of its queue", a=(0, 4, "unattributed"))
    # Only a release can explain the gap before b, until time on the queue shows up that no submission owns.
    stray = fixtures.tiny([("a", "gfx", 0, 4), ("b", "gfx", 6, 8)], [("p1", 8, "b")])
    stray["complete"].remove("releases:gfx")
    expect(moved(b, stray)["p1", "a"], (0, 0, "hidden"), "a gap on a queue whose work is all on record")
    stray["spans"].append({"id": "sampled", "queue": "gfx", "start": 4, "end": 6})
    expect(moved(b, stray)["p1", "a"], (0, 4, "unknown"), "a span without a submission")
    # A tenth of one third of a unit is no whole internal step. Its range has to be rounded outward.
    third = {"drift_ppm": 0, "rate": [1, 3], "pairs": [{"clock": 0, "cpu": 0, "err": 0}, {"clock": 3, "cpu": 1, "err": 0}]}
    thin = fixtures.tiny([("a", "gfx", 0, 1)], [("p1", 1, "a")], clocks={"gfx": third},
                         latency={"gfx": 0, "present": 1})
    # Without the second pair the clock could step after the first one and nobody would see it.
    early = deepcopy(thin)
    early["clocks"]["gfx"]["pairs"].pop()
    expect([len(b.analyze(ev)["notes"]) for ev in (thin, early)], [0, 1], "notes about clock pairs")
    low, high, _ = moved(b, thin, 10)["p1", "a"]
    expect(low <= 1 / 30 <= high, True, f"a tenth of a third: {low} to {high}")
    kinds = {n: [p["kind"] for p in b.analyze(cases[n])["presents"]] for n in cases}
    expect(kinds["many to one"], ["one-to-one", "many-to-one"], "kinds")
    expect(kinds["frame spill-over"], ["one-to-one", "delayed"], "kinds")
    expect(kinds["no identity"], ["ambiguous"], "kinds")
    expect(kinds["satisfied wait unrecorded"], ["partly known"], "kinds")


def refusals(b):
    good = fixtures.named()["complete"]

    def bad(what, change):
        ev = deepcopy(good)
        change(ev)
        try:
            b.analyze(ev)
        except b.Refused:
            return
        raise AssertionError("accepted " + what)

    def none_explains(e):
        # `draw` starts late. Its waits are not claimed, but nothing in the file ended before it.
        e.update(candidates=["final"])
        e["spans"][0].update(start=1)
        e["complete"].remove("waits:gfx")

    b.analyze(good)
    bad("a repeated submission", lambda e: e["submissions"].append(dict(e["submissions"][0], ordinal=9)))
    bad("a repeated ordinal", lambda e: e["submissions"][1].update(ordinal=1))
    bad("a repeated signal", lambda e: e["signals"].append(dict(e["signals"][0], submission="long")))
    bad("the same signal twice", lambda e: e["signals"].append(dict(e["signals"][0])))
    bad("a repeated wait", lambda e: e["waits"].append(e["waits"][0]))
    bad("a repeated present", lambda e: e["presents"].append(dict(e["presents"][0], id="p2")))
    bad("a repeated span id", lambda e: e["spans"].append(dict(e["spans"][0], id="long")))
    bad("overlapping spans of one submission", lambda e: e["spans"].append(dict(e["spans"][0], id="again")))
    bad("fence values against queue order", lambda e: e["signals"][0].update(value=9))
    bad("a wait on work that ended later", lambda e: e["waits"].append({"by": "comp", "queue": "gfx", "value": 2}))
    bad("a hole in a complete queue", lambda e: e["submissions"][3].update(ordinal=4))
    bad("a start nothing explains", lambda e: e["spans"][3].update(start=9, end=10) or e["presents"][0].update(end=10))
    bad("a start nothing explains, though no wait is claimed", lambda e: (
        e["presents"][0].update(start=10, end=10), e["complete"].remove("waits:present")))
    bad("a start nothing explains, ahead of every candidate", none_explains)
    bad("a contradiction that no single start shows", lambda e: (e.clear(), e.update(fixtures.together())))
    bad("a missing present in a complete lane", lambda e: e["presents"].append(dict(e["presents"][0], id="p3", number=3)))
    bad("a signal without its fence", lambda e: e["signals"][0].pop("fence"))
    bad("a wait without its fence", lambda e: e["waits"][0].pop("fence"))
    bad("a CPU span without its kind", lambda e: e.update(cpu=[{"id": "x", "thread": "main", "start": 0, "end": 0}]))
    bad("a release time without its clock", lambda e: e.update(releases=[{"event": "draw", "at": 0}]))
    bad("a release on an unknown clock", lambda e: e.update(releases=[{"event": "draw", "at": 0, "clock": "copy"}]))
    bad("a deciding release with a time", lambda e: e.update(
        releases=[{"event": "draw", "at": 0, "clock": "cpu", "decided": True}]))
    bad("a negative latency", lambda e: e["latency"].update(gfx=-1))
    bad("an unknown span across work of its lane", lambda e: e.update(unknown=[
        {"id": "gap", "lane": "gfx", "start": 3, "end": 5}]))
    bad("a cycle", lambda e: e["edges"].append({"from": "final", "to": "draw"}))
    bad("an unknown field", lambda e: e["spans"][0].update(guess=1))
    bad("a clock without its fields", lambda e: e["clocks"].update(comp={}))
    bad("a negative error", lambda e: e["clocks"].update(comp={"drift_ppm": 0, "pairs": [{"clock": 0, "cpu": 0, "err": -1}]}))
    bad("clock pairs that cannot both hold", lambda e: e["clocks"].update(comp={"drift_ppm": 0, "pairs": [
        {"clock": 0, "cpu": 0, "err": 1}, {"clock": 5, "cpu": 8, "err": 1}]}))
    bad("a clock that puts a wait before its signal", lambda e: e["clocks"].update(
        comp={"drift_ppm": 0, "pairs": [{"clock": 0, "cpu": 1, "err": 0}]}))
    bad("a wait as a cost", lambda e: e.update(candidates=["nap"], cpu=[
        {"id": "nap", "thread": "main", "start": 0, "end": 0, "kind": "wait"}]))


def parity(b, seeds=range(6)):
    seen = 0
    graphs = list(schedules()) + [(f"random {s}", fixtures.graph(random.Random(s))) for s in seeds]
    for name, rows in graphs:
        wrong, count = adapters.disagreements(rows, EXPOSURE, b.analyze)
        expect(wrong, [], f"{name} against exposure.py")
        seen += count
    return len(graphs), seen


def sound(b, seeds=range(500)):
    """Every enumerated outcome lies inside the bounds. Also how often a bound is reached."""
    tally = Counter()
    for seed in seeds:
        case = enumerated(seed)
        if case is None:
            tally["not enumerated"] += 1
            continue
        evidence, events, percent, found, worlds, true = case
        if true not in found:
            raise RuntimeError(f"seed {seed}: the enumerator lost the true timeline")
        for i, r in enumerate(b.analyze(evidence, cuts=(percent,))["exposure"]):
            (low, high), real = r["earlier"], [f[i] / 100 for f in found]
            if low > min(real) or high is not None and high < max(real):
                raise AssertionError(f"seed {seed}, {r}: enumerated {min(real)} to {max(real)}")
            tally["intervals"] += 1
            tally["lower reached"] += low == min(real)
            tally["upper reached"] += high == max(real)
            tally["exact"] += low == min(real) and high == max(real)
            tally["zero width"] += low == high
            if i:
                gap = [(f[i] - f[i - 1]) / 100 for f in found]
                near, far = r["interval_shorter"]
                if near is not None and near > min(gap) or far is not None and far < max(gap):
                    raise AssertionError(f"seed {seed}, {r}: interval change {min(gap)} to {max(gap)}")
        tally["files"] += 1
        tally["two events"] += len(events) == 2
        tally["worlds"] += worlds
    return tally


def contained(b, seeds=range(60)):
    """Forget part of a complete graph. The answer of exposure.py on the whole graph must stay inside."""
    tally = Counter()
    for seed in seeds:
        rng = random.Random(seed)
        rows = fixtures.graph(rng, 3)
        evidence = fixtures.forget(rows, rng, *((0.1, 0.15) if seed % 2 else (0, 0.03)))
        before = EXPOSURE.replay(rows)[0]
        for r in b.analyze(evidence)["exposure"]:
            i = int(r["present"][7:]) - 1
            true = (before[i] - EXPOSURE.replay(rows, r["candidate"], r["cut_percent"])[0][i]) / 100
            low, high = r["earlier"]
            if low > true or high is not None and high < true:
                raise AssertionError(f"seed {seed}, {r}: the complete graph says {true}")
            tally[r["status"]] += 1
    return tally


def alter(evidence, rng):
    """Change one time, one wait or one claim. False where the change makes no sense."""
    how = rng.choice(["end", "end", "start", "claim", "wait", "release"])
    if how in ("start", "end"):
        r = rng.choice([r for r in evidence["spans"] + evidence["presents"] if how in r])
        r[how] = rng.choice([-1, 1, 2]) + (r[how] if type(r[how]) is int else r[how][1])
        return not type(r.get("start")) is type(r["end"]) is int or r["start"] <= r["end"]
    if how == "claim":
        named = sorted(fixtures.lanes(evidence))
        left = [f for f in ["lanes"] + [f"{c}:{x}" for c in bounds.CLASSES for x in named] if f not in evidence["complete"]]
        evidence["complete"] += rng.sample(left, min(2, len(left)))
        return bool(left)
    rows = evidence["waits"] if how == "wait" else [r for r in evidence["releases"] if "at" in r]
    if rows:
        key = "value" if how == "wait" else "at"
        r = rng.choice(rows)
        r[key] += rng.choice([-1, 1, 2])
    return bool(rows)


def omissions(evidence):
    """Files that say less: one optional field, claim or record gone, with every claim that its absence makes untrue."""
    def without(change):
        less = deepcopy(evidence)
        change(less)
        return less

    lane = {s["id"]: s["queue"] for s in evidence["submissions"]} | {p["id"]: "present" for p in evidence["presents"]}
    lane |= {c["id"]: c["thread"] for c in evidence.get("cpu", [])}

    def unclaim(ev, event, *kinds):
        gone = {f"{k}:{lane[event]}" for k in kinds if event in lane} | {f"event:{event}"}
        ev["complete"] = [f for f in ev["complete"] if f not in gone]

    def drop(key, kinds, event):
        for i in range(len(evidence.get(key, []))):
            def change(ev, i=i):
                r = ev[key].pop(i)
                if kinds:
                    unclaim(ev, r[event], *kinds)
                else:
                    ev["complete"] = [f for f in ev["complete"] if not f.startswith("signals:")]
            yield without(change)

    for i, p in enumerate(evidence["presents"]):
        if "start" in p:
            yield "present start", without(lambda ev, i=i: ev["presents"][i].pop("start"))
        if "flown" in p:
            def anonymous(ev, i=i):
                ev["presents"][i].pop("flown")
                unclaim(ev, p["id"], "waits")
            yield "flown", without(anonymous)
    for i, r in enumerate(evidence.get("releases", [])):
        if len(r) > 1:
            yield "release time", without(lambda ev, i=i: ev["releases"].__setitem__(i, {"event": r["event"]}))
    for x in evidence.get("latency", {}):
        yield "latency", without(lambda ev, x=x: ev["latency"].pop(x))
    if "pacing" in evidence:
        yield "pacing", without(lambda ev: ev.pop("pacing"))
    for x in evidence["clocks"]:
        yield "clock", without(lambda ev, x=x: ev["clocks"].pop(x))
    for f in evidence["complete"]:
        yield "claim", without(lambda ev, f=f: ev["complete"].remove(f))
    for less in drop("waits", ["waits"], "by"):
        yield "wait", less
    for less in drop("edges", ["waits", "work"], "to"):
        yield "edge", less
    for less in drop("releases", ["releases"], "event"):
        yield "release", less
    for less in drop("signals", [], None):
        yield "signal", less
    for i in range(len(evidence["spans"])):
        yield "span", without(lambda ev, i=i: ev["spans"].pop(i))


def levels(seeds):
    """How often each level of evidence proves what is true of a synthetic frame. No range may miss the truth."""
    table = {}
    for level, name in enumerate(fixtures.LEVELS):
        for latency in (20, None, 0):
            t = table[f"{name}, " + ("no bound" if latency is None else f"bound of {latency}")] = Counter()
            for seed in seeds:
                items, waits = fixtures.pipeline(random.Random(seed))
                evidence = fixtures.recorded(items, waits, level, latency)
                try:
                    rows = bounds.analyze(evidence, cuts=(100,))["exposure"]
                except bounds.Refused:
                    t["refused"] += 1
                    continue
                before, frame = fixtures.forward(items), {x["id"]: x["frame"] for x in items}
                after = {c: fixtures.forward(items, [c], 100) for c in evidence["candidates"]}
                for r in rows:
                    p, c = r["present"], r["candidate"]
                    if frame[c] > frame[p]:
                        continue
                    true, (low, high) = (before[p] - after[c][p]) / 100, r["earlier"]
                    if latency != 0 and not (low <= true and (high is None or true <= high)):
                        raise AssertionError(f"{name}, latency {latency}, seed {seed}, {r}: the truth is {true}")
                    kind = "exposed" if true else "hidden"
                    t[kind] += 1
                    t[f"{kind}, said so"] += r["status"] == kind
    return table


CHECKS = (situations, refusals, parity, sound, contained)

BUGS = {
    "ignore the calibration error": ('p["err"]) for p in row["pairs"]]', '0) for p in row["pairs"]]'),
    "ignore clock drift": ("* ppm // 1_000_000) if ppm else 0", "* 0) if ppm else 0"),
    "assume a release lies inside the window": ("if not node.fixed:", "if True:"),
    "place an unknown span although two orders fit": (
        "            if first and last:\n                a.blind = b.blind = True\n            elif first:",
        "            if first:"),
    "read every clock as the CPU clock": ('"cpu" if row is None and base not in self.queues else base', '"cpu"'),
    "treat an unrecorded wait as absent": ('direct = not self.has(v, "waits") or v.unsure', "direct = False"),
    "read a missing latency as none": ("if lane in listed else INF for lane", "if lane in listed else 0 for lane"),
    "read a present without a start as free": ('{"start": UNREAD, **r}', '{"start": r["end"], **r}'),
    "read a release without a time as the cause": ('if "decided" in r:', 'if "at" not in r:'),
    "read a release on the clock of its lane": ('lane = r.get("clock", "cpu")', "lane = node.lane"),
    "join a wait by queue and value alone": ("values = self.signals.get((queue, fence), {})",
                                             "values = {v: n for (q, _), s in self.signals.items() if q == queue "
                                             "for v, n in s.items()}"),
    "let a start follow its cause late without a bound": ("return self.latency[node.lane]\n", "return INF\n"),
    "forget the latency in the least gap": ("return max([0, near - late]", "return max([0, near]"),
    "accept a start nothing explains": ("need(binds or fixed or v.released or early <= reach,", "need(True,"),
    "report a lower end above the upper end": ('need(a <= b, f"no timeline', 'need(True, f"no timeline'),
    "accept a missing present in a complete lane": (
        'need(number + 1 == r["number"] or "work:present" not in self.complete,', "need(True,"),
    "trust a CPU wait without its target": ('self.last[r["id"]].blind = True', "pass"),
    "leave a lane complete despite an unowned span": ("self.complete.discard(f\"work:{r['queue']}\")", "pass"),
    "round the upper end down": ("-(-most * percent // 100)", "most * percent // 100"),
    "take every window to start at zero": ("early, latest = -d[s][0] - self.origin, d[0][s] - self.origin",
                                           "early, latest = -d[s][0], d[0][s]"),
    "count a partly known association as whole": ("whole = all(", "whole = True or all("),
    "let a present skip two display steps": ("+ self.grid[0] - 1 if self.grid", "+ 2 * self.grid[0] - 1 if self.grid"),
    "take the first listed work of a queue for the first there is": (
        'node.unsure = previous is None and f"work:{queue}" not in self.complete', "pass"),
    "forget hidden work behind one of several causes": (
        "listed = self.full(v) and not stepped and not any(v.after.values())", "listed = self.full(v) and not stepped"),
    "widen a start whose causes are all on record": ("                if listed:\n", "                if False:\n"),
    "let work behind another cause decide a start": ("if lag or near <= reach and not least(x, 0, -INF):",
                                                     "if lag or near <= reach:"),
    "let unclaimed work behind another cause decide a start": (
        "if lagged or near <= reach and not least(x, 0, -INF):", "if lagged or near <= reach:"),
    "move a present by part of a display step": ("step(move) if self.stepped(v) else move\n            if", "move\n            if"),
    "stay silent about clock pairs on one side": ("self.open.append(clock)", "pass"),
    "treat a gap as a fixed release": ('lagged = not self.has(v, "work") or direct and hidden', "lagged = False"),
    "treat a gap as a dependency": ('fixed = not self.has(v, "releases") or lagged', "fixed = False"),
    "add up overlapping causes": (
        "move = max((high[u] + (far if self.stepped(v) else 0) for u, far in binds.items() if high[u]), default=0)",
        "move = sum(high[u] + (far if self.stepped(v) else 0) for u, far in binds.items())"),
    "forget the slack of a recorded cause": ("[far + high[u] for u, far in sure]", "[high[u] for u, far in sure]"),
    "drop a wait that was already satisfied": (
        'self.await_(self.target(r["by"]), r)', 'r.get("satisfied") or self.await_(self.target(r["by"]), r)'),
    "join a present to the nearest submission": (
        "            else:\n                node.unsure = True\n            self.found[name] = found",
        "            else:\n                found = max((n for n in self.nodes if n.index in self.owner), "
        "key=lambda n: (n.end[1] <= node.start[1], n.end[1]))\n"
        "                self.link(found, node)\n            self.found[name] = found"),
    "trust a present without identity": (
        "            else:\n                node.unsure = True\n            self.found[name] = found",
        "            self.found[name] = found"),
    "take the next signal for a missing one": (
        'if value in values or f"signals:{queue}" in self.complete:', "if above is not None:"),
    "ignore a hole in the queue order": ("if reached is not None and ordinal != reached + 1:", "if False:"),
    "assume a present never waits for the display": (
        "and (self.grid is not None or not self.paced)", "and self.grid is not None"),
    "accept a repeated signal": ('need(whole(r["value"], "value") not in values,', "need(True,"),
    "stop the recursion after one step": ("for _ in range(count + 1):\n            new = list(more)",
                                          "for _ in range(1):\n            new = list(more)"),
}


def broken(old, new):
    source = (HERE / "bounds.py").read_text(encoding="utf-8")
    if source.count(old) != 1:
        raise RuntimeError(f"the bug no longer applies once: {old}")
    module = types.ModuleType("broken_bounds")
    exec(compile(source.replace(old, new), "broken_bounds.py", "exec"), module.__dict__)
    return module


def caught_by(module):
    for check in CHECKS:
        try:
            check(module)
        except AssertionError:
            return check.__name__
        except module.Refused:
            return check.__name__ + ", refused good evidence"
    return None


class Bounds(unittest.TestCase):
    def test_named_situations(self):
        situations(bounds)

    def test_refuses_malformed_repeated_and_contradictory_evidence(self):
        refusals(bounds)

    def test_equals_exposure_on_complete_graphs(self):
        graphs, values = parity(bounds, range(60))
        print(f"\n{values} values on {graphs} complete graphs equal exposure.py", file=sys.stderr)
        self.assertGreater(values, 4000)

    def test_contains_every_enumerated_timeline(self):
        tally = sound(bounds, range(1500))
        print("\n" + ", ".join(f"{k} {v}" for k, v in tally.items()), file=sys.stderr)
        self.assertLess(tally["not enumerated"], 30)
        self.assertGreater(tally["exact"], 0.9 * tally["intervals"])

    def test_named_situations_against_the_enumerator(self):
        for name, evidence in fixtures.named().items():
            tiny = oracle.Tiny(evidence)
            shown = [p["id"] for p in evidence["presents"]]
            for (present, candidate), (low, high, _) in moved(bounds, evidence).items():
                found, worlds = tiny.outcomes([candidate], 100)
                real = [f[shown.index(present)] / 100 for f in found]
                self.assertGreater(worlds, 0, name)
                self.assertLessEqual(low, min(real), (name, candidate))
                self.assertGreaterEqual(high, max(real), (name, candidate))
                # The one known loose end: an unknown grid allows a zero that a gap this long rules out.
                if name != "unknown pacing":
                    self.assertEqual((low, high), (min(real), max(real)), (name, candidate))

    def test_contains_the_answer_of_the_complete_graph(self):
        tally = contained(bounds, range(300))
        print("\n" + ", ".join(f"{k} {v}" for k, v in sorted(tally.items())), file=sys.stderr)
        self.assertGreater(tally["exposed"], 100)
        self.assertGreater(tally["hidden"], 100)

    def test_a_whole_set_of_submissions_is_whole(self):
        """Forget part of a complete graph. Only sets marked whole may be read as everything behind a present."""
        tally = Counter()
        for seed in range(1500):
            rng = random.Random(seed)
            rows = fixtures.graph(rng, 3)
            evidence = fixtures.forget(rows, rng, *((0.1, 0.15) if seed % 2 else (0, 0.03)))
            sent, behind, line, shown = {s["id"] for s in evidence["submissions"]}, {}, [], set()
            for r in rows:
                behind[r["id"]] = set(r["deps"]).union(*(behind[d] for d in r["deps"]))
            showed = {}
            for r in rows:
                if r["name"] == "present":
                    showed[r["id"]] = line[-1] if line else None
                elif r["lane"] == "graphics":
                    line.append(r["id"])
            for join in bounds.analyze(evidence, cuts=(100,))["presents"]:
                name = join["present"]
                true, shown = (behind[name] - shown) & sent, shown | behind[name]
                tally[join["kind"]] += 1
                if "whole" not in join:
                    continue
                if join["submissions"]:
                    self.assertEqual(join["last"], showed[name], (seed, join))
                self.assertLessEqual(set(join["submissions"]) - shown, set(), (seed, join))
                if join["whole"]:
                    self.assertEqual(set(join["submissions"]), true, (seed, join))
                elif set(join["submissions"]) != true:
                    tally["partly known and in fact larger or shifted"] += 1
                self.assertEqual(join["kind"] in ("one-to-one", "many-to-one") and not join["whole"], False)
        print("\n" + ", ".join(f"{k} {v}" for k, v in sorted(tally.items())), file=sys.stderr)
        self.assertGreater(min(tally[k] for k in ("one-to-one", "many-to-one", "partly known")), 50)
        self.assertGreater(tally["partly known and in fact larger or shifted"], 50)

    def test_deleted_edges_that_exposure_accepts(self):
        """Consistency is not completeness: some deletions pass validation and change the answer in silence."""
        accepted = wrong = 0
        rows = dict(schedules())["steady ahead"]
        names = sorted({r["name"] for r in rows})
        whole = {(n, p): EXPOSURE.replay(rows, n, p)[0] for n in names for p in (10, 100)}
        before = EXPOSURE.replay(rows)[0]
        for i, r in enumerate(rows):
            for d in r["deps"]:
                less = deepcopy(rows)
                less[i]["deps"].remove(d)
                try:
                    EXPOSURE.validate(less)
                except ValueError:
                    continue
                accepted += 1
                wrong += any(EXPOSURE.replay(less, n, p)[0] != v for (n, p), v in whole.items())
                evidence = adapters.from_events(less)
                evidence["complete"].remove("waits:" + ("present" if r["name"] == "present" else "lane " + r["lane"]))
                for got in bounds.analyze(evidence)["exposure"]:
                    f = next(x["frame"] for x in rows if x["id"] == got["present"]) - 1
                    true = (before[f] - whole[got["candidate"], got["cut_percent"]][f]) / 100
                    self.assertTrue(got["earlier"][0] <= true <= got["earlier"][1], (r["id"], d, got, true))
        self.assertEqual((accepted, wrong), (15, 4))

    def test_refusal_means_no_timeline_fits(self):
        refused = empty = fits = 0
        for seed in range(1200):
            case = enumerated(seed)
            if case is None:
                continue
            rng, evidence = random.Random(seed), deepcopy(case[0])
            if not alter(evidence, rng):
                continue
            try:
                worlds = oracle.Tiny(evidence).outcomes(case[1], 100, limit=2000)[1]
            except OverflowError:
                continue
            try:
                rows = bounds.analyze(evidence)["exposure"]
                empty += not worlds
                fits += worlds > 0
                self.assertFalse([r for r in rows if None not in r["earlier"] and r["earlier"][0] > r["earlier"][1]])
            except bounds.Refused as why:
                refused += 1
                self.assertEqual(worlds, 0, (seed, str(why)))
        print(f"\n{refused} altered files refused, none had a timeline. {fits} passed and had one, {empty} passed and "
              "had none", file=sys.stderr)
        self.assertGreater(refused, 200)
        self.assertLess(empty, 0.05 * refused)

    def test_leaving_something_out_never_narrows_a_range(self):
        """A recorder that writes less may only learn less. `lag` is no such field: it marks work nobody recorded."""
        tried = Counter()
        files = list(fixtures.named().values()) + [c[0] for c in map(enumerated, range(250)) if c]
        for evidence in files:
            full = {(r["present"], r["candidate"], r["cut_percent"]): r for r in bounds.analyze(evidence)["exposure"]}
            for what, less in omissions(evidence):
                tried[what] += 1
                for r in bounds.analyze(less)["exposure"]:
                    had = full[r["present"], r["candidate"], r["cut_percent"]]
                    for part in ("earlier", "interval_shorter"):
                        if part in r:
                            (low, high), (a, b) = r[part], had[part]
                            self.assertTrue(low is None or a is not None and low <= a, (what, r, had))
                            self.assertTrue(high is None or b is not None and high >= b, (what, r, had))
        print("\nleft out: " + ", ".join(f"{k} {v}" for k, v in sorted(tried.items())), file=sys.stderr)
        self.assertGreater(min(tried[k] for k in ("present start", "flown", "release time", "latency", "pacing", "clock")), 30)

    def test_what_each_level_of_evidence_can_decide(self):
        """Pipelined synthetic frames whose starts follow their causes 1 to 20 us late."""
        table = levels(range(30))
        for name, t in table.items():
            print(f"\n{name}: exposed {t['exposed, said so']} of {t['exposed']}, hidden {t['hidden, said so']} of "
                  f"{t['hidden']}, refused {t['refused']} files", end="", file=sys.stderr)
        print(file=sys.stderr)
        bound, zero = "bound of 20", "bound of 0"
        self.assertEqual([table[f"{level}, {bound}"]["refused"] for level in fixtures.LEVELS], [0] * 4)
        self.assertEqual(table[f"{fixtures.LEVELS[0]}, {bound}"]["exposed, said so"], 0)
        whole = table[f"{fixtures.LEVELS[3]}, {bound}"]
        self.assertEqual((whole["exposed, said so"], whole["hidden, said so"]), (whole["exposed"], whole["hidden"]))
        # The model without a delay cannot read such a file at all.
        self.assertEqual(table[f"{fixtures.LEVELS[3]}, {zero}"]["refused"], 30)

    def test_every_bug_is_caught(self):
        self.assertIsNone(caught_by(bounds), "the checks must pass before a bug can be blamed for a failure")
        survivors = []
        for name, (old, new) in BUGS.items():
            check = caught_by(broken(old, new))
            print(f"\n{name}: {check or 'SURVIVED'}", end="", file=sys.stderr)
            if not check:
                survivors.append(name)
        print(file=sys.stderr)
        self.assertEqual(survivors, [])


class Facts(unittest.TestCase):
    def find(self, name):
        got = facts.search(fixtures.named()[name])
        return {f["fact"]: f for f in got["facts"]}, got["needs"]

    def test_an_unobserved_dependency_flips_the_conclusion(self):
        rows, needs = self.find("unexplained gap")
        self.assertEqual(rows["cause:b"]["flips"], [{"present": "p1", "candidate": "a", "when": {
            "hidden": "an outside time", "exposed": "a fixed delay after a"}}])
        # The same missing fact decides which of the two costs comes first.
        self.assertEqual(rows["cause:b"]["swaps"], ["p1"])
        self.assertEqual(needs, [{"present": "p1", "candidate": "a", "facts": ["cause:b"], "enough": True}])

    def test_the_send_time_decides_an_unlisted_wait(self):
        rows, _ = self.find("unlisted wait of final")
        self.assertEqual({f["candidate"] for f in rows["cause:final"]["flips"]}, {"comp", "draw"})
        self.assertEqual(rows["cause:long"]["decides"], [])

    def test_a_missing_signal(self):
        rows, needs = self.find("missing fence")
        self.assertIn("long at p1 (hidden)", rows["signal:comp:own:1"]["decides"])
        self.assertEqual({n["facts"][0] for n in needs}, {"work:comp"})

    def test_a_supplied_fact_never_widens_a_bound(self):
        tried = 0
        files = list(fixtures.named().values()) + [c[0] for c in map(enumerated, range(60)) if c]
        for evidence in files:
            model = bounds.Model(evidence)
            before = {(r["present"], r["candidate"], r["cut_percent"]): r["earlier"] for r in bounds.analyze(evidence)["exposure"]}
            for fact, answers in facts.missing(evidence, model).items():
                for answer, changed in answers:
                    if facts.quiet(changed) is None:
                        continue
                    tried += 1
                    for r in bounds.analyze(changed)["exposure"]:
                        low, high = before[r["present"], r["candidate"], r["cut_percent"]]
                        self.assertGreaterEqual(r["earlier"][0], low, (fact, answer, r))
                        if high is not None:
                            self.assertLessEqual(r["earlier"][1], high, (fact, answer, r))
        self.assertGreater(tried, 500)


class Inputs(unittest.TestCase):
    def test_order_and_nearness_create_no_association(self):
        # Three presents and three submissions, each ending one tick before its present.
        ev = fixtures.tiny([("a", "gfx", 0, 4), ("b", "gfx", 4, 9), ("c", "gfx", 9, 14)],
                           [("p1", 5, None), ("p2", 10, None), ("p3", 15, None)], complete=["lanes", "work:gfx"])
        got = bounds.analyze(ev)
        self.assertEqual([p["kind"] for p in got["presents"]], ["ambiguous"] * 3)
        self.assertEqual([p["candidates"] for p in got["presents"]], [["a"], ["a", "b"], ["a", "b", "c"]])
        self.assertFalse([r for r in got["exposure"] if r["status"] == "exposed"])

    def test_a_present_with_an_unlisted_submission_is_missing(self):
        ev = fixtures.named()["unexplained gap"]
        ev["presents"][0]["flown"] = "elsewhere"
        got = bounds.analyze(ev)
        self.assertEqual(got["presents"][0]["kind"], "missing")
        self.assertEqual({r["status"] for r in got["exposure"]}, {"unattributed"})

    def test_a_span_without_a_submission_stays_unattributed(self):
        ev = fixtures.named()["complete"]
        ev["spans"].append({"id": "sampled", "queue": "comp", "start": 2, "end": 4})
        got = {r["candidate"]: r for r in bounds.analyze(ev)["exposure"] if r["cut_percent"] == 100}
        self.assertEqual(got["sampled"]["status"], "unattributed")
        self.assertEqual(got["final"]["status"], "exposed")

    def test_a_tick_rate_changes_no_result(self):
        want = moved(bounds, fixtures.named()["complete"])
        ev = fixtures.named()["complete"]
        for s in ev["spans"]:
            if s["submission"] == "comp":
                s.update(start=1000 + 25 * s["start"], end=1000 + 25 * s["end"])
        clock = ev["clocks"]["comp"] = {"rate": [1, 25], "drift_ppm": 0, "pairs": [{"clock": 1000, "cpu": 0, "err": 0}]}
        self.assertEqual(moved(bounds, ev), want)
        # One third of a unit is not a whole step. Rounding may widen a range but never refuses true times.
        for s in ev["spans"]:
            if s["submission"] == "comp":
                s.update(start=(s["start"] - 1000) // 25 * 3 + 1, end=(s["end"] - 1000) // 25 * 3 + 1)
        clock.update(rate=[1, 3], pairs=[{"clock": 0, "cpu": -1, "err": 1}])
        for key, (low, high, _) in moved(bounds, ev).items():
            self.assertTrue(low <= want[key][0] and want[key][1] <= high, (key, low, high))

    def test_the_example_and_the_command_line(self):
        run = lambda *args: subprocess.run([sys.executable, "-B", str(HERE / "bounds.py"), *map(str, args)],
                                           capture_output=True, text=True)
        out = run("example.json", "--json")
        self.assertEqual(out.returncode, 0, out.stderr)
        got = json.loads(out.stdout)
        self.assertEqual({r["status"] for r in got["exposure"]}, {"hidden", "exposed", "bounded", "unknown"})
        with tempfile.TemporaryDirectory() as folder:
            twice = Path(folder, "twice.json")
            twice.write_text('{"unit": "us", "unit": "ticks"}')
            out = run(twice)
            self.assertEqual(out.returncode, 2)
            self.assertIn("repeated key", out.stderr)
            events = Path(folder, "events.json")
            events.write_text(json.dumps(dict(schedules())["steady serial"]))
            out = run(events, "--no-facts")
            self.assertEqual(out.returncode, 0, out.stderr)
            self.assertIn("equal to exposure.py on all 96 values", out.stderr)
            out = run(events, "--evidence", folder)
            self.assertEqual(out.returncode, 2)
            self.assertIn("no exposure.py at the given path", out.stderr)

    def test_a_missing_companion_says_how_to_get_it(self):
        with tempfile.TemporaryDirectory() as folder:
            with self.assertRaisesRegex(ValueError, "git fetch origin a3ec1d4.*--evidence"):
                adapters.companion("exposure.py", root=Path(folder))
            place = Path(folder, "reports/frame/evidence")
            place.mkdir(parents=True)
            (place / "exposure.py").write_text("MARK = 1\n")
            with redirect_stderr(io.StringIO()) as said:
                self.assertEqual(adapters.companion("exposure.py", root=Path(folder)).MARK, 1)
            self.assertIn("differs from the tested version", said.getvalue())


STAGES = "[" + ", ".join(["0"] * 24 + ["5000", "9000"]) + "]"


def trace_line(frame, interval, skipped=0):
    return (f"2030-01-02T03:04:{5 + frame % 50:02}.000000Z  INFO jaxe_gpu::frame_trace: frame trace frame={frame} mark=0 "
            f"interval_us={interval} prepare_us=2000 gpu_wait_us=6000 pipeline_max_us=0 draws=10 compiled=0 "
            f"shader_misses=0 pending=0 base_presents=1 non_ok=0 present_us=100 storage_us=0 storage_bytes=0 "
            f"residency_us=0 pacing_hold_us=0 skipped={skipped} stages_us={STAGES}\n")


class Traces(unittest.TestCase):
    """`frame trace` rows by themselves place no event, whatever their counters say."""

    def test_trace_rows_leave_every_signal_unattributed(self):
        with tempfile.TemporaryDirectory() as folder:
            log = Path(folder, "synthetic.log")
            log.write_text("".join(trace_line(n, 10_000 + n) for n in range(1, 13)))
            got = adapters.trace_report(log)
        self.assertEqual((got["read"], len(got["rows"])), (12, 8))
        for row in got["rows"]:
            self.assertEqual(row["association"], "missing")
            self.assertEqual({(s["status"], *s["earlier"]) for s in row["signals"]}, {("unattributed", 0, None)})
        self.assertIn("gpu_wait", {s["signal"] for s in got["rows"][0]["signals"]})
        self.assertTrue({"flown", "span", "waits", "releases", "clock"} <= got["missing"].keys())

    def test_a_drive_run_is_matched_by_frame_tails_and_stays_missing(self):
        whole, partial = self.drive(), self.drive(lost=(3, 250, 611))
        self.assertGreater(min(whole["matched"], partial["matched"]), 0)
        for got in (whole, partial):
            self.assertEqual({r["association"] for r in got["rows"]}, {"missing"})
            # With rows lost the checker matches by time and length, so no fixed method may be claimed.
            self.assertLessEqual({r["trace_row"] for r in got["rows"]}, {"matched by frame_tails.py", "none"})

    def drive(self, lost=()):
        """The report of a synthetic one-lap run whose log lacks some rows."""
        start = 1_800_000_000_000
        with tempfile.TemporaryDirectory() as folder:
            at, seconds, log = start - 1000, [], []
            for second in range(40):
                values = [20_000 + 37 * ((second * 50 + n) % 1999) for n in range(20)]
                for n, us in enumerate(values):
                    at += us / 1000
                    stamp = datetime.fromtimestamp((at + 0.3) / 1000, timezone.utc).isoformat(timespec="microseconds")[:-6] + "Z"
                    log.append(stamp + trace_line(second * 20 + n + 1, us)[27:])
                seconds.append(f"{round(at)},{' '.join(map(str, values))}")
            Path(folder, "perf.csv").write_text("unix_ms,present_us\n" + "\n".join(seconds) + "\n")
            Path(folder, "stderr.log").write_text("".join(x for i, x in enumerate(log) if i not in lost))
            Path(folder, "tp-log.txt").write_text(
                "route: 6 points, 400.0 m a lap, 1 laps, speed=20, up 6 m\n"
                f"lap 1 start unix={start / 1000:.3f} utc=test\nlap 1 end unix={start / 1000 + 20:.3f} utc=test (finished)\n")
            got = adapters.run_report(folder)
        self.assertNotIn(folder, json.dumps(got))
        return got


def sweep(first, last):
    """The enumerator and the deleted parts, one seed at a time. Prints every failure and the totals."""
    if first >= last:
        raise SystemExit("--sweep FIRST LAST: LAST is not included and has to be larger")
    failures = 0
    for name, check in (("enumerated", sound), ("deleted parts", contained)):
        total = Counter()
        for seed in range(first, last):
            try:
                total += check(bounds, [seed])
            except (AssertionError, RuntimeError, bounds.Refused) as why:
                failures += 1
                print(f"{name}, seed {seed}: {why}")
            enumerated.cache_clear()
        print(f"{name}, seeds {first} to {last - 1}: " + ", ".join(f"{k} {v}" for k, v in sorted(total.items())))
    print(f"{failures} failures")
    return failures


if __name__ == "__main__":
    if sys.argv[1:2] == ["--sweep"]:
        first, last = sys.argv[2:] if len(sys.argv) == 4 else sys.exit("expected --sweep FIRST LAST")
        sys.exit(bool(sweep(int(first), int(last))))
    unittest.main()
