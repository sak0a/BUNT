"""Synthetic timelines: random ones that withhold known facts, and the named situations of the tests."""


def forward(items, cut=(), percent=0):
    """Ends of a timeline whose every cause is known, in hundredths."""
    ends = {}
    for x in items:
        start = max([x["release"] * 100] + [ends[d] + lag * 100 for d, lag in x["causes"]]) + x.get("late", 0) * 100
        if x.get("grid"):
            period, phase = (v * 100 for v in x["grid"])
            start = phase - (phase - start) // period * period
        ends[x["id"]] = start + x["cost"] * (100 - percent if x["id"] in cut else 100)
        x.setdefault("start", start // 100)
        x.setdefault("end", ends[x["id"]] // 100)
    return ends


def withheld(rng, submissions=(2, 4), presents=(1, 2), cost=3):
    """A random timeline, and evidence of it that never claims more than it recorded.

    Every start follows its last cause by a fixed delay within its lane's latency, which is often zero.
    """
    items, last, flags = [], {}, {"lanes": True}
    ev = {"unit": "ticks", "submissions": [], "spans": [], "signals": [], "waits": [], "edges": [],
          "releases": [], "cpu": [], "presents": [], "unknown": [], "clocks": {}, "latency": {}}
    late = {lane: rng.choice([0, 0, 0, 1, 2]) for lane in ("gfx", "comp", "thread", "present")}
    grid = rng.choice([None, None, None, (rng.randint(2, 3), 0)])
    unpaced = rng.random() < 0.15
    if not unpaced:
        ev["pacing"] = {"period": grid[0], "phase": grid[1]} if grid else "immediate"
    shift = {"gfx": 0, "comp": rng.randint(-1, 1)}
    fifo, ordinals, seconds, timers = {}, {"gfx": 0, "comp": 0}, {}, []

    def lose(flag):
        flags[flag] = False

    def item(name, lane, causes, extra=True):
        for c in ("waits", "work", "releases"):
            flags.setdefault(f"{c}:{lane}", True)
        causes = list(causes) + ([(fifo[lane], 0)] if lane in fifo else [])
        release = 0
        if extra and items and rng.random() < 0.15:
            causes.append((rng.choice(items)["id"], rng.randint(0, 2)))
            lose(f"work:{lane}")
        if extra and rng.random() < 0.15:
            release = rng.randint(1, 5)
            if rng.random() < 0.5:
                timers.append((name, lane, release))
            else:
                lose(f"releases:{lane}")
        x = {"id": name, "lane": lane, "causes": causes, "release": release,
             "cost": rng.randint(0, cost), "late": rng.randint(0, late[lane])}
        items.append(x)
        fifo[lane] = name
        return x

    count, shown = rng.randint(*submissions), rng.randint(*presents)
    cuts = sorted(rng.sample(range(1, count), shown - 1)) + [count] if count >= shown else [count]
    aside = rng.choice(["thread", "wait", "unknown", None, None])
    holes = set()
    for n in range(1, count + 1):
        queue = "gfx" if n == count or rng.random() < 0.6 else "comp"
        name, causes = f"s{n}", []
        others = [x for x in items if x["lane"] in shift and x["lane"] != queue and x["id"] != "a1"]
        ordinals[queue] += 1
        if others and rng.random() < 0.6:
            to = rng.choice(others)
            causes.append((to["id"], 0))
            if rng.random() < 0.75 and to["id"] not in holes:
                fence = rng.choice(sorted(to["values"]))
                # A wait for an unsignaled value ends with the next signal above it. Own values are two apart.
                between = fence == "own" and rng.random() < 0.3
                ev["waits"].append({"by": name, "queue": to["lane"], "fence": fence,
                                    "value": to["values"][fence] - between})
            else:
                lose(f"waits:{queue}")
        x = item(name, queue, causes)
        # A second fence on the same queue counts on its own, so its values repeat those of the first.
        x["values"] = {"own": ordinals[queue] * 2}
        flags.setdefault(f"signals:{queue}", True)
        if rng.random() < 0.3:
            seconds[queue] = seconds.get(queue, 0) + rng.randint(1, 2)
            x["values"]["second"] = seconds[queue]
        if n < count and rng.random() < 0.08 and n not in cuts:
            holes.add(name)
            lose(f"work:{queue}")
            lose(f"signals:{queue}")
            ev["waits"] = [w for w in ev["waits"] if w["by"] != name]
            timers = [t for t in timers if t[0] != name]
        else:
            ev["submissions"].append({"id": name, "queue": queue, "ordinal": ordinals[queue]})
            for fence, value in x["values"].items():
                if rng.random() < 0.9:
                    ev["signals"].append({"queue": queue, "fence": fence, "value": value, "submission": name})
                else:
                    lose(f"signals:{queue}")
        if n == 1 and aside:
            on = rng.choice(["thread", "gfx"]) if aside == "unknown" else "thread"
            item("a1", on, [(name, 0)] if rng.random() < 0.5 and on != queue else [], extra=aside == "unknown")
            items[-1]["aside"] = aside
            if aside == "wait":
                items[-1]["cost"] = items[-1]["late"] = 0
        if n in cuts:
            number = len(ev["presents"]) + 1
            shown_last = next((x["id"] for x in reversed(items) if x["lane"] == "gfx" and x["id"] != "a1"), None)
            flown = None if shown_last in holes else shown_last
            causes = [(shown_last, 0)] if shown_last else []
            p = item(f"p{number}", "present", causes, extra=False)
            p["grid"], p["cost"] = grid, rng.randint(0, 1)
            row = {"id": p["id"], "number": number}
            if flown and rng.random() < 0.85:
                row["flown"] = flown
            elif causes:
                lose("waits:present")
            ev["presents"].append(row)
    if not ev["submissions"]:
        return None
    forward(items)
    at = {x["id"]: x for x in items}
    loose = rng.choice(items)["id"] if rng.random() < 0.3 else None

    def times(x):
        by = shift.get(x["lane"], 0)
        s, e = x["start"] - by, x["end"] - by
        if x["id"] == loose:
            return ([s - rng.randint(0, 1), s], [e, e + 1]) if rng.random() < 0.5 else (s, [e - 1 if e > s else e, e + 1])
        return s, e

    for x in items:
        s, e = times(x)
        if x["id"] in holes:
            continue
        if x["lane"] == "present":
            row = next(p for p in ev["presents"] if p["id"] == x["id"])
            row.update(start=s, end=e)
            if rng.random() < 0.15:
                del row["start"]
        elif x["id"] == "a1":
            if x["aside"] == "unknown":
                ev["unknown"].append({"id": "a1", "lane": x["lane"], "start": s, "end": e})
            elif x["aside"] == "thread":
                ev["cpu"].append({"id": "a1", "thread": "thread", "start": s, "end": e, "kind": "work"})
                if any(d in at and at[d]["lane"] != "thread" for d, _ in x["causes"]):
                    if x["causes"][0][0] in holes or rng.random() < 0.3:
                        lose("waits:thread")
                    else:
                        ev["edges"].append({"from": x["causes"][0][0], "to": "a1"})
            else:
                ev["cpu"].append({"id": "a1", "thread": "thread", "start": max(0, x["start"] - 1), "end": x["end"], "kind": "wait"})
                if x["causes"] and x["causes"][0][0] not in holes:
                    ev["edges"].append({"from": x["causes"][0][0], "to": "a1"})
                lose("work:thread")
                lose("releases:thread")
                lose("waits:thread")
        elif rng.random() < 0.9:
            ev["spans"].append({"submission": x["id"], "start": s, "end": e})
    for name, lane, r in timers:
        if name in holes or rng.random() < 0.3 or name == "a1":
            lose(f"releases:{lane}")
            continue
        x, how = at[name], rng.random()
        before = max([0] + [at[d]["end"] + lag for d, lag in x["causes"]])
        if how < 0.15:
            ev["releases"].append({"event": name})
        elif how < 0.3 and r >= before:
            ev["releases"].append({"event": name, "decided": True})
        elif how < 0.65:
            ev["releases"].append({"event": name, "clock": "cpu", "at": r})
        else:
            ev["releases"].append({"event": name, "clock": lane, "at": r - shift.get(lane, 0)})
    if rng.random() < 0.9:
        for q in shift:
            if q in lanes(ev):
                off = rng.randint(0, 1)
                ev["clocks"][q] = {"pairs": [{"clock": 5, "cpu": 5 + shift[q] + rng.choice([-off, off]), "err": off}], "drift_ppm": 0}
    ev["latency"] = {lane: n for lane, n in late.items() if lane in lanes(ev) and rng.random() < 0.85}
    if {x["lane"] for x in items} - lanes(ev):
        lose("lanes")  # a lane whose only work was dropped cannot be claimed as listed
    kept = rng.choice([0.8, 1])
    ev["complete"] = [f for f, true in sorted(flags.items()) if true and rng.random() < kept
                      and (f == "lanes" or f.split(":")[1] in lanes(ev))]
    ev["candidates"] = [x["id"] for x in items if x["id"] not in holes and x["lane"] != "present"
                        and x.get("aside") in (None, "thread")]
    return (ev, items) if ev["candidates"] else None


def lanes(ev):
    return {s["queue"] for s in ev["submissions"]} | {c["thread"] for c in ev["cpu"]} | {
        u["lane"] for u in ev["unknown"]} | {"present"}


# ---- complete graphs in the format of exposure.py, and evidence of them with facts withheld ----

def graph(rng, frames=4):
    """A complete random schedule with four lanes and timers. Times are multiples of 1000."""
    rows, last, ends, shown = [], {}, {}, None

    def emit(frame, lane, name, cost, *deps):
        key = f"{name}{frame}"
        deps = [d for d in dict.fromkeys([last.get(lane), *deps]) if d]
        start = max((ends[d] for d in deps), default=0)
        ends[key] = start + 1000 * cost
        rows.append({"id": key, "frame": frame, "lane": lane, "name": name if name in ("latch", "present") else key,
                     "deps": deps, "start": start, "end": ends[key]})
        last[lane] = key
        return key

    def timer(frame, chance):
        if rng.random() < chance:
            after = max(ends.values(), default=0) // 1000
            return emit(frame, f"timer{len(rows)}", f"timer{len(rows)}_", after + rng.randint(0, 3))

    for f in range(1, frames + 1):
        latch = emit(f, "cpu", "latch", rng.randint(1, 3), timer(f, 0.2), shown)
        work = [latch]
        for lane, name in rng.sample([("copy", "upload"), ("compute", "light"), ("graphics", "scene"),
                                      ("compute", "blur"), ("graphics", "hud")], rng.randint(3, 5)):
            others = [w for w in work if rng.random() < 0.5]
            work.append(emit(f, lane, name, rng.randint(0, 9), latch if rng.random() < 0.7 else None,
                             timer(f, 0.1), *others))
        shown = emit(f, "graphics", "present", rng.randint(0, 1), latch, *rng.sample(work, 1))
    return rows


def forget(rows, rng, drop=0.1, unrecorded=0.15):
    """Evidence of a complete graph. Dropped rows, edges, times and clock errors are never claimed as known."""
    queues = {"copy", "compute", "graphics"}
    place = lambda r: "present" if r["name"] == "present" else r["lane"]
    by = {r["id"]: r for r in rows}
    gone = {r["id"] for r in rows if r["lane"].startswith("timer") or r["name"] not in ("latch", "present")
            and rng.random() < drop}
    true = {f"{c}:{place(r)}" for r in rows if not r["lane"].startswith("timer") for c in ("waits", "work", "releases")}
    ev = {"unit": "us", "pacing": "immediate", "submissions": [], "spans": [], "signals": [], "waits": [],
          "edges": [], "releases": [], "cpu": [], "presents": [], "clocks": {}, "latency": {}}
    skew = {q: (rng.randint(-5, 5), rng.choice([0, 1])) for q in sorted(queues)}
    ordinals = dict.fromkeys(queues, 0)

    def clock(lane, t):
        if lane not in queues:
            return t
        return t + t // 1000 * skew[lane][1] + skew[lane][0]

    for r in rows:
        lane, key = r["lane"], r["id"]
        if lane in queues:
            ordinals[lane] += 1
        if key in gone:
            true.discard(f"work:{lane}")
            continue
        times = {"start": clock(place(r), r["start"]), "end": clock(place(r), r["end"])}
        if r["name"] == "present":
            ev["presents"].append(dict(times, id=key, number=r["frame"], queue=lane, ordinal=ordinals[lane]))
        elif lane in queues:
            ev["submissions"].append({"id": key, "queue": lane, "ordinal": ordinals[lane], "frame": r["frame"]})
            ev["signals"].append({"queue": lane, "fence": "own", "value": 3 * ordinals[lane], "submission": key})
            if rng.random() < 0.9:
                ev["spans"].append(dict(times, submission=key))
        else:
            ev["cpu"].append(dict(times, id=key, thread=lane, kind="work"))
        for d in r["deps"]:
            u = by[d]
            if u["lane"] == lane and u["name"] != "present":
                continue  # queue order already says so
            if u["lane"].startswith("timer"):
                if rng.random() < 0.5:
                    on = rng.choice([place(r), "cpu"])
                    ev["releases"].append({"event": key, "clock": on, "at": clock(on, u["end"])})
                else:
                    true.discard(f"releases:{place(r)}")
            elif d in gone or rng.random() < unrecorded:
                true.discard(f"waits:{place(r)}")
            else:
                ev["edges"].append({"from": d, "to": key})
    for q in sorted({s["queue"] for s in ev["submissions"]}):
        k, err = 1000 * rng.randint(0, 40), rng.choice([0, 30])
        ev["clocks"][q] = {"drift_ppm": 1000 * skew[q][1], "pairs": [
            {"clock": clock(q, k), "cpu": k + rng.randint(-err, err), "err": err}]}
    listed = {s["queue"] for s in ev["submissions"]} | {"graphics", "cpu", "present"}
    ev["latency"] = {lane: 0 for lane in sorted(listed) if rng.random() < 0.85}
    ev["complete"] = sorted(t for t in true if t.split(":")[1] in listed)
    if queues & {r["lane"] for r in rows} <= listed:
        ev["complete"].append("lanes")
    ev["candidates"] = [r["id"] for r in rows if r["id"] not in gone and r["name"] not in ("latch", "present")]
    return ev


# ---- pipelined frames whose starts follow their causes late, as on real queues ----

LEVELS = ("spans, identity and clocks", "and the waits that were performed",
          "and CPU spans with sends, work and releases claimed", "and every wait, claimed")


def pipeline(rng, frames=3, late=20):
    """Frames sent by one thread to two queues, two in flight at most, in microseconds. (`items`, waits)"""
    items, last, waits = [], {}, []

    def item(name, lane, cost, *causes):
        causes = [c for c in dict.fromkeys([last.get(lane), *causes]) if c]
        # The first event sits at the window start. Every other start follows its last cause by 1 to `late`.
        items.append({"id": name, "lane": lane, "causes": [(c, 0) for c in causes], "release": 0, "cost": cost,
                      "late": rng.randint(min(1, late), late) if causes else 0, "frame": int(name.split(".")[1])})
        last[lane] = name
        return name

    for f in range(1, frames + 1):
        comp, drawn = None, []
        for k in range(rng.randint(5, 8)):
            full = f"present.{f - 2}" if k == 0 and f > 2 else None
            send = item(f"cpu.{f}.{k}", "main", rng.randint(200, 1400), full)
            draw = item(f"gfx.{f}.{k}", "gfx", rng.randint(200, 3000), send, comp if rng.random() < 0.6 else None)
            waits += [(draw, comp)] if (comp, 0) in items[-1]["causes"] else []
            drawn.append(draw)
            if k in (1, 3):
                on = rng.choice(drawn)
                comp = item(f"comp.{f}.{k}", "comp", rng.randint(500, 5000), send, on)
                waits.append((comp, on))
        item(f"present.{f}", "present", 0, drawn[-1])
    forward(items)
    return items, waits


def recorded(items, waits, level, latency):
    """What a recorder of this level writes down (see LEVELS). It claims nothing that is untrue."""
    by, place = {x["id"]: x for x in items}, {}
    pair = [{"clock": t, "cpu": t, "err": 3} for t in (0, max(x["end"] for x in items))]
    ev = {"unit": "us", "pacing": "immediate", "submissions": [], "spans": [], "signals": [], "waits": [], "edges": [],
          "cpu": [], "presents": [], "unknown": [],
          "clocks": {q: {"drift_ppm": 5, "pairs": pair} for q in ("gfx", "comp")}}
    for x in items:
        times = {"start": x["start"], "end": x["end"], "frame": x["frame"]}
        if x["lane"] == "present":
            ev["presents"].append(dict(times, id=x["id"], number=x["frame"],
                                       flown=next(c for c, _ in x["causes"] if by[c]["lane"] == "gfx")))
        elif x["lane"] == "main":
            if level >= 2:
                ev["cpu"].append(dict(times, id=x["id"], thread="main", kind="work"))
        else:
            place[x["id"]] = n = 1 + sum(by[p]["lane"] == x["lane"] for p in place)
            ev["submissions"].append({"id": x["id"], "queue": x["lane"], "ordinal": n, "frame": x["frame"]})
            ev["spans"].append({"submission": x["id"], "start": x["start"], "end": x["end"]})
            ev["signals"].append({"queue": x["lane"], "fence": "own", "value": n, "submission": x["id"]})
        if level >= 2:
            ev["edges"] += [{"from": c, "to": x["id"]} for c, _ in x["causes"]
                            if by[c]["lane"] != x["lane"] and "main" in (by[c]["lane"], x["lane"])]
    for a, b in waits:
        # The engine performs no wait for work that is done when it asks, here when the waiting work was sent.
        sent = max(by[c]["end"] for c, _ in by[a]["causes"] if by[c]["lane"] == "main")
        if level == 3 or level and by[b]["end"] > sent:
            ev["waits"].append({"by": a, "queue": by[b]["lane"], "fence": "own", "value": place[b]})
    if latency is not None:
        ev["latency"] = {lane: latency for lane in sorted(lanes(ev))}
    if level >= 2:
        ev["complete"] = everything(ev, *([] if level == 3 else ["waits:gfx", "waits:comp"]))
    ev["candidates"] = list(place)
    return ev


# ---- the named situations ----

def tiny(work, presents, waits=(), complete="all", **more):
    """`work` lists (id, queue, start, end). Each submission signals its ordinal on its queue. Presents cost nothing."""
    ev = {"unit": "ticks", "pacing": "immediate", "submissions": [], "spans": [], "signals": [], "presents": [], "edges": [],
          "waits": [{"by": a, "queue": q, "fence": "own", "value": v, "satisfied": True} for a, q, v in waits], "clocks": {}}
    count = {}
    for name, queue, start, end in work:
        count[queue] = count.get(queue, 0) + 1
        ev["submissions"].append({"id": name, "queue": queue, "ordinal": count[queue], "frame": 1})
        ev["signals"].append({"queue": queue, "fence": "own", "value": count[queue], "submission": name})
        if start is not None:
            ev["spans"].append({"submission": name, "start": start, "end": end})
        ev["clocks"][queue] = {"same_as": "cpu"}
    for i, (name, end, flown) in enumerate(presents, 1):
        ev["presents"].append(dict({"id": name, "number": i, "frame": 1, "start": end, "end": end},
                                   **({"flown": flown} if flown else {})))
    ev.update(more)
    ev.setdefault("latency", dict.fromkeys(sorted(lanes(dict({"cpu": [], "unknown": []}, **ev))), 0))
    ev["complete"] = everything(ev) if complete == "all" else list(complete)
    return ev


def everything(ev, *less):
    named = lanes(dict({"cpu": [], "unknown": []}, **ev))
    return [f for f in ["lanes"] + [f"{c}:{x}" for x in sorted(named) for c in ("waits", "work", "releases")]
            if f not in less]


BLOCKING = [("draw", "gfx", 0, 1), ("long", "gfx", 1, 7), ("comp", "comp", 1, 8), ("final", "gfx", 8, 9)]
WAITS = [("comp", "gfx", 1), ("final", "comp", 1)]


def together():
    """No timeline fits, although each start by itself has a cause that could explain it."""
    ev = tiny([("c0", "comp", 4, 4), ("c1", "comp", 5, 6), ("g2", "gfx", None, None)], [("p1", 3, "c0")], [("g2", "comp", 2)])
    ev["clocks"]["comp"] = {"drift_ppm": 0, "pairs": [{"clock": 12, "cpu": 9, "err": 1}]}
    ev["complete"] = everything(ev, "waits:comp", "waits:gfx", "waits:present")
    return ev


def named():
    """One small file per situation the model has to tell apart."""
    p = [("p1", 9, "final")]
    offset = {"gfx": {"same_as": "cpu"}, "comp": {"drift_ppm": 0, "pairs": [
        {"clock": 100, "cpu": 0, "err": 0}, {"clock": 109, "cpu": 9, "err": 0}]}}
    sent = tiny([("a", "gfx", 0, 4), ("b", "comp", 104, 108)], [("p1", 8, "b")], [("b", "gfx", 1)], clocks=offset)
    side = [("a", "gfx", 0, 4), ("c", "comp", 0, 5), ("b", "gfx", 5, 7)]
    cases = {
        # `long` runs six ticks and delays nothing. `draw` runs one tick and the final pass needs it.
        "complete": tiny(BLOCKING, p, WAITS),
        "missing fence": tiny(BLOCKING, p, WAITS),
        "unlisted wait of final": tiny(BLOCKING, p, WAITS[:1]),
        "satisfied wait": tiny([("a", "gfx", 0, 5), ("c", "comp", 0, 4), ("b", "gfx", 5, 7)], [("p1", 7, "b")], [("b", "comp", 1)]),
        "satisfied wait unrecorded": tiny([("a", "gfx", 0, 5), ("c", "comp", 0, 4), ("b", "gfx", 5, 7)], [("p1", 7, "b")]),
        "delayed timestamps": tiny(BLOCKING, p, WAITS),
        "unexplained gap": tiny([("a", "gfx", 0, 4), ("b", "gfx", 6, 8)], [("p1", 8, "b")]),
        "gap from a timer": tiny([("a", "gfx", 0, 4), ("b", "gfx", 6, 8)], [("p1", 8, "b")], releases=[{"event": "b", "clock": "cpu", "at": 6}]),
        "gap from hidden work": tiny([("a", "gfx", 0, 4), ("b", "gfx", 6, 8)], [("p1", 8, "b")],
                                     edges=[{"from": "a", "to": "b", "lag": True}]),
        "unmeasured submission": tiny([("a", "gfx", 0, 4), ("m", "gfx", None, None), ("b", "gfx", 6, 8)], [("p1", 8, "b")]),
        "many to one": tiny([("a", "gfx", 0, 1), ("b", "gfx", 1, 3), ("c", "gfx", 3, 6)], [("p1", 1, "a"), ("p2", 6, "c")]),
        "frame spill-over": tiny([("a", "gfx", 0, 6), ("b", "gfx", 6, 8)], [("p1", 6, "a"), ("p2", 8, "b")]),
        "no identity": tiny([("a", "gfx", 0, 4), ("c", "comp", 0, 6), ("b", "gfx", 4, 7)], [("p1", 7, None)]),
        "identity claimed but absent": tiny([("a", "gfx", 0, 4), ("c", "comp", 0, 4)], [("p1", 4, None)]),
        "display grid": tiny([("a", "gfx", 0, 5)], [("p1", 8, "a")], pacing={"period": 4, "phase": 0}),
        "unknown pacing": tiny([("a", "gfx", 0, 5)], [("p1", 8, "a")]),
        "calibration error": tiny([("a", "gfx", 0, 6), ("c", "comp", 0, 5), ("b", "gfx", 6, 8)], [("p1", 8, "b")], [("b", "comp", 1)]),
        "overlapping calibration": tiny([("a", "gfx", 0, 6), ("c", "comp", 0, 5), ("b", "gfx", 6, 8)], [("p1", 8, "b")], [("b", "comp", 1)]),
        "release before the window": tiny([("a", "gfx", 0, 2)], [("p1", 2, "a")], releases=[{"event": "a", "clock": "gfx", "at": -2}]),
        # The clock error lets the release of b fall before the window. That leaves b two ticks early at most, not one.
        "release perhaps before the window": tiny([("a", "gfx", 3, 4), ("b", "gfx", 4, 5)], [("p1", 5, "b")],
                                                  releases=[{"event": "a", "clock": "gfx", "at": 3},
                                                            {"event": "b", "clock": "gfx", "at": 1}]),
        # Nothing says whether the empty unknown span ran just before b or just after it.
        "unknown span at one instant": tiny([("a", "comp", 0, 2), ("b", "gfx", 2, 2)], [("p1", 2, "b")],
                                            unknown=[{"id": "gap", "lane": "gfx", "start": 2, "end": 2}]),
        # What is left out is unknown. None of these may read as knowledge.
        "release without its time": tiny([("a", "gfx", 0, 4), ("b", "gfx", 4, 8)], [("p1", 8, "b")],
                                         releases=[{"event": "b"}]),
        "release that decided": tiny([("a", "gfx", 0, 4), ("b", "gfx", 4, 8)], [("p1", 8, "b")],
                                     releases=[{"event": "b", "decided": True}]),
        "present without its start": tiny([("a", "gfx", 0, 4), ("b", "comp", 0, 8)], [("p1", 8, "a")]),
        # b starts one tick after a, and just as c ends. Nobody recorded what b waited for.
        "no latency": tiny(side, [("p1", 7, "b")]),
        "latency of one tick": tiny(side, [("p1", 7, "b")]),
        "latency not given": tiny(side, [("p1", 7, "b")]),
        "late start with every cause on record": tiny([("a", "gfx", 0, 4), ("b", "gfx", 5, 9)], [("p1", 9, "b")]),
        # The same instant, read from the clock of the CPU or of the queue.
        "release on the CPU clock": dict(sent, releases=[{"event": "b", "clock": "cpu", "at": 1}]),
        "release on the queue clock": dict(sent, releases=[{"event": "b", "clock": "comp", "at": 101}]),
        # Two fences of one queue reach the value 2. The copy waits for the second one, which `g3` signals.
        "two fences with equal values": tiny(
            [("g1", "gfx", 0, 1), ("g2", "gfx", 1, 2), ("g3", "gfx", 2, 8), ("up", "copy", 8, 9)], [("p1", 9, "up")]),
        "second fence without its signal": tiny(
            [("g1", "gfx", 0, 1), ("g2", "gfx", 1, 2), ("g3", "gfx", 2, 8), ("up", "copy", 8, 9)], [("p1", 9, "up")]),
        # The rest pins how tight a range is where the file allows more than the obvious bound.
        "last cause just before a display step": tiny([("a", "gfx", 0, 4), ("b", "gfx", 4, 5)], [("p1", 6, "b")],
                                                      pacing={"period": 3, "phase": 0}),
        "late present on a display grid": tiny([("b", "gfx", 3, 4)], [("p1", 6, "b")],
                                               pacing={"period": 2, "phase": 0},
                                               clocks={"gfx": {"drift_ppm": 0, "pairs": []}}),
        "previous present next in line": tiny([("a", "gfx", 0, 2), ("b", "gfx", 2, 4)], [("p1", 3, "a"), ("p2", 5, "b")]),
        "work already behind the previous present": tiny(
            [("a", "gfx", 0, 3), ("b", "gfx", 3, 5)], [("p1", 6, "a"), ("p2", 9, "b")],
            pacing={"period": 3, "phase": 0}, candidates=["b"]),
        "unclaimed wait on work long done": tiny([("a", "comp", 0, 2), ("b", "gfx", 0, 7)], [("p1", 9, "b")]),
        "hidden work after one of two causes": tiny([("a", "gfx", 0, 5), ("c", "comp", 0, 3), ("b", "gfx", 7, 9)], [("p1", 9, "b")],
                                                    edges=[{"from": "c", "to": "b", "lag": True}]),
        "present behind unlisted work of its queue": tiny([("a", "comp", 0, 4)], [("p1", 4, None)],
                                                          edges=[{"from": "a", "to": "p1"}]),
        "window start other than zero": tiny([("a", "gfx", 10, 14), ("b", "gfx", 14, 16)], [("p1", 16, "b")], start=10),
        "cpu wait without its target": tiny(
            [("a", "gfx", 0, 5), ("b", "gfx", 7, 9)], [("p1", 9, "b")],
            cpu=[{"id": "sleep", "thread": "main", "start": 0, "end": 5, "kind": "wait"},
                 {"id": "send", "thread": "main", "start": 5, "end": 7, "kind": "work"}],
            edges=[{"from": "send", "to": "b"}]),
        "cpu wait": tiny([("a", "gfx", 0, 5), ("b", "gfx", 7, 9)], [("p1", 9, "b")],
                         cpu=[{"id": "begin", "thread": "main", "start": 0, "end": 2, "kind": "work"},
                              {"id": "sleep", "thread": "main", "start": 2, "end": 5, "kind": "wait"},
                              {"id": "send", "thread": "main", "start": 5, "end": 7, "kind": "work"}],
                         waits=[("sleep", "gfx", 1)], edges=[{"from": "send", "to": "b"}]),
        "queue full": tiny([("a", "gfx", 0, 5), ("b", "gfx", 7, 9)], [("p1", 5, "a"), ("p2", 9, "b")],
                           cpu=[{"id": "admit", "thread": "main", "start": 0, "end": 5, "kind": "wait"},
                                {"id": "send", "thread": "main", "start": 5, "end": 7, "kind": "work"}],
                           edges=[{"from": "p1", "to": "admit"}, {"from": "send", "to": "b"}]),
    }

    def change(name, less=(), **more):
        cases[name].update(more)
        cases[name]["complete"] = everything(cases[name], *less)

    change("missing fence", signals=[s for s in cases["missing fence"]["signals"] if s["queue"] == "gfx"],
           less=["work:comp"])
    change("unlisted wait of final", ["waits:gfx", "releases:gfx"])
    change("satisfied wait unrecorded", ["waits:gfx"])
    spans = [dict(s, end=[6, 8]) if s["submission"] == "comp" else dict(s) for s in cases["delayed timestamps"]["spans"]]
    change("delayed timestamps", ["releases:gfx"], spans=spans)
    change("unexplained gap", ["work:gfx", "releases:gfx"])
    change("unmeasured submission", ["releases:gfx"])
    change("no identity", ["waits:present", "releases:present"])
    del cases["unknown pacing"]["pacing"], cases["release perhaps before the window"]["pacing"]
    change("release perhaps before the window", clocks={"gfx": {"drift_ppm": 0, "pairs": [{"clock": 5, "cpu": 4, "err": 1}]}})
    own = lambda *pairs: {"gfx": {"same_as": "cpu"}, "comp": {"drift_ppm": 0, "pairs": [
        {"clock": c, "cpu": t, "err": e} for c, t, e in pairs]}}
    change("calibration error", clocks=own((0, 0, 1)))
    change("overlapping calibration", clocks=own((0, 0, 1), (5, 6, 1)))
    cases["frame spill-over"]["presents"][1]["frame"] = 2
    del cases["present without its start"]["presents"][0]["start"]
    change("present without its start", ["waits:present"])
    change("release without its time", ["work:gfx", "waits:gfx", "releases:gfx"])
    for name in ("no latency", "latency of one tick", "latency not given"):
        change(name, ["waits:gfx"])
    cases["latency of one tick"]["latency"]["gfx"] = 1
    del cases["latency not given"]["latency"]["gfx"], cases["late start with every cause on record"]["latency"]
    second = {"queue": "gfx", "fence": "second"}
    change("two fences with equal values",
           signals=cases["two fences with equal values"]["signals"] + [dict(second, value=2, submission="g3")],
           waits=[dict(second, by="up", value=2)])
    change("second fence without its signal", ["releases:copy"], waits=[dict(second, by="up", value=2)])
    del cases["late present on a display grid"]["presents"][0]["start"]
    change("late present on a display grid", ["work:gfx", "waits:gfx", "releases:gfx"])
    for name, late in (("late present on a display grid", 1), ("previous present next in line", 1),
                       ("work already behind the previous present", 2)):
        change(name, latency=dict(cases[name]["latency"], present=late))
    change("unclaimed wait on work long done", ["waits:present"])
    del cases["unclaimed wait on work long done"]["pacing"]
    cases["present behind unlisted work of its queue"]["presents"][0].update(queue="gfx", ordinal=2)
    change("present behind unlisted work of its queue", ["work:gfx"])
    return cases
