"""Which single missing fact could decide a result, and the fewest facts that would."""
from copy import deepcopy

import bounds

# Missing facts, the record that would carry each and where the engine could take it.
# No log holds one of these records today. README.md names the partial source.
FIELDS = {
    "flown": "present record: title present number, meter ordinal, frame token, flown submission, path taken "
             "(host.rs, before each meter.frame; frame_schedule.rs begin for the deferred result)",
    "span": "submission record: number, queue, fence, first and last GPU tick, coverage (host.rs relay_land)",
    "signal": "which submission signals which value of which fence (host.rs send_lists and signal)",
    "waits": "every wait with its target, the ones skipped as already satisfied included "
             "(host.rs order, both returns; relay_wait; frame_schedule.rs begin)",
    "releases": "send time of each submission and start and end of paced or timed waits (cardzones.rs Sending)",
    "release": "when a release known only to have happened came, and on which clock",
    "latency": "the longest delay between the last cause of a start and the start, per lane, from a measurement",
    "work": "coverage flags: copy queue, synchronous and unmeasured lists, dropped rows (cardzones.rs)",
    "lanes": "a statement that every queue and thread with work is listed",
    "clock": "clock pair per queue with a read bracket (host.rs queue_clock drops the CPU half today)",
    "time": "the event's own timestamp in place of a later observation",
    "pacing": "present interval, and the display grid when one applies",
    "cause": "what the start waited for: a named wait, the send time or a timer",
}
MOST = 60  # answers tried per fact


def flag(evidence, *names):
    out = deepcopy(evidence)
    out.setdefault("complete", [])
    out["complete"] += [n for n in names if n not in out["complete"]]
    return out


def add(evidence, key, row):
    out = deepcopy(evidence)
    out[key] = [r for r in out.get(key, []) if key != "edges" or (r["from"], r["to"]) != (row["from"], row["to"])]
    if row not in out[key]:
        out[key].append(row)
    return out


def even(low, high, count=5):
    """Whole numbers spread over a range, both ends included."""
    if high - low < count:
        return list(range(low, high + 1))
    return sorted({low + (high - low) * i // (count - 1) for i in range(count)})


def missing(evidence, model):
    """{fact: [(answer, evidence with that answer)]}"""
    goes, comes = {}, {}
    for name in model.first:
        if name not in model.opaque:
            goes[model.target(name).index] = name
        comes[model.last[name].index] = name
    out = {}
    lost = lambda name: name not in model.complete
    hidden = lost("lanes") or any(lost(f"work:{x}") for x in model.lanes)
    pairs = {}
    for v in model.nodes:
        for u in model.nodes:
            if (v.index in goes and u.index in comes and u is not v
                    and v.index not in model.before[u.index] and model.apart(u, v)[1] >= 0):
                pairs.setdefault(v.lane, []).append((u, v))
    for lane in sorted(model.lanes):
        near = pairs.get(lane, [])
        name = f"waits:{lane}"
        if lost(name):
            base = flag(evidence, name)
            out[name] = [("nothing further", base)] + [
                (f"{goes[v.index]} waits for {comes[u.index]}",
                 add(base, "edges", {"from": comes[u.index], "to": goes[v.index]})) for u, v in near
                if u.lane != lane and u.index not in model.before[v.index] and not model.has(v, "waits")][:MOST]
        name = f"releases:{lane}"
        starts = [goes[v.index] for v in model.nodes if v.lane == lane and v.index in goes and not v.fixed
                  and not v.released and not model.has(v, "releases")]
        if lost(name):
            base = flag(evidence, name)
            out[name] = [("nothing further", base)] + [
                (f"{x} started at an outside time", decided(base, x)) for x in starts][:MOST]
        name = f"work:{lane}"
        if lost(name):
            base = flag(evidence, name)
            out[name] = [("nothing further", base)] + [
                (f"hidden work after {comes[u.index]} held {goes[v.index]}",
                 add(base, "edges", {"from": comes[u.index], "to": goes[v.index], "lag": True})) for u, v in near
                if not model.has(v, "work")][:MOST]
        for v in model.nodes:
            if v.lane != lane or v.index not in goes or model.full(v) or v.released:
                continue
            x, base = goes[v.index], flag(evidence, f"event:{goes[v.index]}")
            waits = not model.has(v, "waits") or v.unsure
            delay = not model.has(v, "work") or waits and hidden
            answers = [("only what is recorded", base)]
            if delay or not model.has(v, "releases"):
                answers.append(("an outside time", decided(base, x)))
            for u in [u for u, w in near if w is v]:
                name = comes[u.index]
                if waits and u.lane != lane and u.index not in model.before[v.index]:
                    answers.append((f"a wait for {name}", add(base, "edges", {"from": name, "to": x})))
                if delay:
                    answers.append((f"a fixed delay after {name}", add(base, "edges", {"from": name, "to": x, "lag": True})))
            out[f"cause:{x}"] = answers[:MOST]
        if model.latency[lane] == bounds.INF:
            out[f"latency:{lane}"] = [(f"at most {n}", within(evidence, lane, n)) for n in even(0, shortest(model, lane))]
    if lost("lanes"):
        out["lanes"] = [("nothing further", flag(evidence, "lanes"))]
    if not model.paced:
        out["pacing"] = [("nothing further", dict(evidence, pacing="immediate"))]
    for node_id, queue, fence, value in model.dangling:
        listed = [r for r in evidence.get("submissions", []) if r["queue"] == queue]
        out[f"signal:{queue}:{fence}:{value}"] = [
            (f"{r['id']} signals it", add(evidence, "signals", {
                "queue": queue, "fence": fence, "value": value, "submission": r["id"]})) for r in listed]
    for i, (node, _) in enumerate(model.presents):
        if model.found[node.id] is None:
            left = bounds.joined(model, i)["candidates"]
            out[f"flown:{node.id}"] = [
                (f"it showed {x}", dict(evidence, presents=[
                    dict(r, flown=x) if r["id"] == node.id else r for r in evidence["presents"]])) for x in left]
    for clock in sorted(set(model.clock.values()) - {"cpu"}):
        out[f"clock:{clock}"] = offsets(evidence, model, clock)
    for key in ("spans", "cpu", "presents", "unknown"):
        for i, r in enumerate(evidence.get(key, [])):
            loose = [k for k in ("start", "end") if type(r.get(k)) is list and r[k][0] != r[k][1]]
            if loose:
                out[f"time:{r.get('id', r.get('submission'))}"] = corners(evidence, key, i, r)
    for i, r in enumerate(evidence["presents"]):
        if "start" not in r and model.clock["present"] == "cpu":
            out[f"time:{r['id']}"] = [(f"it began at {t}", dict(evidence, presents=[
                dict(q, start=t) if q is r else q for q in evidence["presents"]]))
                for t in starts_at(model, model.first[r["id"]])]
    for r in evidence.get("releases", []):
        if "at" not in r and "decided" not in r:
            # A release before the window start does what the window start does.
            out[f"release:{r['event']}"] = [(f"it came at {t}", dict(evidence, releases=[
                dict(q, at=t, clock="cpu") if q is r else q for q in evidence["releases"]]))
                for t in starts_at(model, model.target(r["event"]), model.origin)]
    for r in evidence.get("submissions", []):
        node = model.first[r["id"]]
        if node.start == (-bounds.INF, bounds.INF):
            out[f"span:{r['id']}"] = measured(evidence, model, node, r["id"])
    return {k: v for k, v in out.items() if not k.startswith("clock") or v is not None}


def decided(evidence, name):
    rows = [r for r in evidence.get("releases", []) if r["event"] != name or "at" in r]
    return dict(deepcopy(evidence), releases=rows + [{"event": name, "decided": True}])


def within(evidence, lane, most):
    return dict(evidence, latency=dict(evidence.get("latency", {}), **{lane: most}))


def shortest(model, lane):
    """The least latency with which recorded causes alone could explain every start on a lane, where one is recorded."""
    most = 0
    for v in model.nodes:
        if v.lane == lane and v.after and not v.fixed and not v.blind and not any(v.after.values()):
            most = max(most, min(model.apart(model.nodes[i], v)[0] for i in v.after))
    return -(-most // bounds.UNIT) if most < bounds.INF else 0


def starts_at(model, node, low=None):
    """A few feasible start times on the CPU clock."""
    s = model.vars(node)[0]
    low, high = -model.d[s][0] if low is None else low, model.d[0][s]
    return [] if high == bounds.INF or low == -bounds.INF else even(-(-low // bounds.UNIT), high // bounds.UNIT)


def offsets(evidence, model, clock):
    """Exact clock pairs spread over the feasible range, or None when the clock is exact already."""
    for node in model.nodes:
        if model.clock[node.lane] == clock and node.start[0] == node.start[1]:
            break
    else:
        return []
    s = model.vars(node)[0]
    low, high = -model.d[s][0], model.d[0][s]
    if low == high:
        return None
    if high == bounds.INF:
        return []
    up, down = model.rate.get(clock, (1, 1))
    tick = node.start[0] * down // (up * bounds.UNIT)
    out = []
    for t in even(-(-low // bounds.UNIT), high // bounds.UNIT):
        row = {"pairs": [{"clock": tick, "cpu": t, "err": 0}], "drift_ppm": model.drift.get(clock, 0), "rate": [up, down]}
        out.append((f"{node.id} started at {t}", dict(evidence, clocks=dict(evidence.get("clocks", {}), **{clock: row}))))
    return out


def corners(evidence, key, i, r):
    out = []
    ends = {k: [x for x in (r[k] if type(r[k]) is list else [r[k]]) if x is not None] for k in ("start", "end") if k in r}
    for a in ends.get("start", [None]):
        for b in ends["end"]:
            rows = list(evidence[key])
            rows[i] = dict(r, end=b) if a is None else dict(r, start=a, end=b)
            out.append((f"{a} to {b}" if a is not None else f"at {b}", dict(evidence, **{key: rows})))
    return out


def measured(evidence, model, node, name):
    """Empty and longest possible spans of a submission whose GPU times were never read."""
    for other in model.nodes:
        if (model.clock[other.lane] == model.clock[node.lane] and other.start[0] == other.start[1]
                and other.start[0] % bounds.UNIT == 0 and model.clock[node.lane] not in model.rate):
            break
    else:
        return []
    zero, (s, t) = model.vars(other)[0], model.vars(node)
    low, high = -model.d[s][zero], model.d[zero][t]
    if high == bounds.INF:
        return []
    a, b = ((other.start[0] + x) // bounds.UNIT for x in (low, high))
    return [(f"{x} to {y}", add(evidence, "spans", {"submission": name, "start": x, "end": y})) for x, y in ((a, a), (a, b))]


def quiet(evidence):
    try:
        return bounds.Model(evidence)
    except bounds.Refused:
        return None


def verdicts(model, percent=100):
    """{(present, candidate): status}, {present: {candidate: (low, high)}}"""
    found, spans = {}, {}
    joins = {p.id: bounds.joined(model, i)["kind"] for i, (p, _) in enumerate(model.presents)}
    for name, cut in model.candidates.items():
        low, high, own = model.shift(cut, percent)
        for p, _ in model.presents:
            known = joins[p.id] != "missing" and not cut <= model.loose
            pair = low[p.index], high[p.index]
            found[p.id, name] = bounds.judge(*pair, sum(own[c] for c in cut), known)
            if known:
                spans.setdefault(p.id, {})[name] = pair
    return found, spans


def leader(spans, a, b):
    if a in spans and b in spans:
        if spans[a][0] > spans[b][1]:
            return a
        if spans[b][0] > spans[a][1]:
            return b
    return None


def search(evidence, needs=True):
    """Try answers to one missing fact at a time. Every listed effect was reached by a tried answer.

    An effect that is not listed may still be possible: only `MOST` answers and few exact times are tried.
    """
    model = bounds.Model(evidence)
    now, spans = verdicts(model)
    open_ = [k for k, status in now.items() if status in ("unknown", "bounded", "unattributed")]
    top = {p: sorted(s, key=lambda n: (-s[n][1], -s[n][0], n))[:2] for p, s in spans.items() if len(s) > 1}
    rows = []
    for fact, answers in sorted(missing(evidence, model).items()):
        reached, order, examples = {}, {}, {}
        for answer, changed in answers:
            other = quiet(changed)
            if other is None:
                continue
            try:
                after, moved = verdicts(other)
            except bounds.Refused:
                continue
            for key in open_:
                if after[key] in ("hidden", "exposed"):
                    reached.setdefault(key, {}).setdefault(after[key], answer)
            for p, pair in top.items():
                first = leader(moved.get(p, {}), *pair)
                if first:
                    order.setdefault(p, {}).setdefault(first, answer)
        rows.append({
            "fact": fact, "record": FIELDS[fact.split(":")[0]], "answers_tried": len(answers),
            "decides": [f"{c} at {p} ({' or '.join(sorted(r))})" for (p, c), r in sorted(reached.items())],
            "flips": [{"present": p, "candidate": c, "when": r} for (p, c), r in sorted(reached.items()) if len(r) > 1],
            "swaps": sorted(p for p, r in order.items() if len(r) > 1),
        })
    out = {"facts": rows}
    if needs:
        out["needs"] = [dict(present=p, candidate=c, **fewest(evidence, model, p, c))
                        for p, c in open_ if now[p, c] != "bounded"]
    return out


def fewest(evidence, model, present, candidate):
    """A set of facts that would decide this result if none of them held a surprise. No fact in it is spare."""
    if model.found[present] is None or model.candidates[candidate] <= model.loose:
        return {"facts": [f"flown:{present}"] if model.found[present] is None else [f"span:{candidate}"], "enough": False}
    steps = {}
    for clock in sorted(set(model.clock.values()) - {"cpu"}):
        tried = offsets(evidence, model, clock)
        if tried:
            steps[f"clock:{clock}"] = lambda e, c=clock, t=tried[len(tried) // 2][1]: dict(
                e, clocks=dict(e.get("clocks", {}), **{c: t["clocks"][c]}))
    for name in ["lanes"] + [f"{c}:{x}" for c in ("work", "releases", "waits") for x in sorted(model.lanes)]:
        if name not in model.complete:
            steps[name] = lambda e, n=name: flag(e, n)
    if not model.paced:
        steps["pacing"] = lambda e: dict(e, pacing="immediate")
    for lane in sorted(model.lanes):
        if model.latency[lane] == bounds.INF:
            steps[f"latency:{lane}"] = lambda e, x=lane: within(e, x, shortest(model, x))

    def enough(names):
        changed = evidence
        for n in steps:
            if n in names:
                changed = steps[n](changed)
        try:
            return verdicts(bounds.Model(changed))[0][present, candidate] in ("hidden", "exposed"), None
        except bounds.Refused as why:
            return False, why.stalled

    while True:
        good, stalled = enough(steps)
        if stalled is None or f"cause:{stalled}" in steps or stalled not in model.first:
            break
        # Complete records would have to name what this start waited for. Assume a time nothing here moves.
        steps[f"cause:{stalled}"] = lambda e, x=stalled: decided(e, x)
    if not good:
        return {"facts": list(steps) + [f"signal:{q}:{f}:{v}" for _, q, f, v in model.dangling], "enough": False}
    names = list(steps)
    for n in list(steps):
        if enough([x for x in names if x != n])[0]:
            names.remove(n)
    return {"facts": names, "enough": True}
