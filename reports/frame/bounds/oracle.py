"""Exhaustive reference for bounds.py on tiny integer timelines. It shares no code or helper with it.

A world gives every event exact times, one offset per clock and, per start, a set of causes and a fixed delay
within its lane's latency. Each start must equal the latest of its causes plus that delay, or the next display
step for a present. Every world the file allows is replayed with the cost cut. Integer times only, clocks at
rate 1 without drift.
"""
from itertools import permutations, product

FINE = 100  # replay in hundredths, so a 10% cut stays whole


class Box:
    def __init__(self, name, lane, s=(None, None), e=(None, None), instant=False):
        self.name, self.lane, self.s, self.e, self.instant = name, lane, s, e, instant
        self.must, self.any_wait, self.anything, self.idle = [], False, False, False
        self.decided, self.timers = False, []  # an outside time set the start, or came at some time before it


def pair_of(v):
    return tuple(v) if isinstance(v, list) else (v, v)


class Tiny:
    def __init__(self, ev):
        self.ev, self.boxes = ev, []
        self.head, self.tail, self.shown = {}, {}, []
        numbers = sorted(p["number"] for p in ev["presents"])
        self.done = set(ev.get("complete", []))
        self.lost = "work:present" in self.done and numbers != list(range(numbers[0], numbers[0] + len(numbers)))
        subs, spans = ev.get("submissions", []), ev.get("spans", [])
        self.queues = {x["queue"] for x in subs} | {p["queue"] for p in ev["presents"] if "queue" in p}
        self.lanes = self.queues | {c["thread"] for c in ev.get("cpu", [])} | {"present"} | {
            u["lane"] for u in ev.get("unknown", [])}
        for p in sorted(ev["presents"], key=lambda p: p["number"]):
            b = self.add(p["id"], "present", pair_of(p.get("start", [None, None])), pair_of(p["end"]))
            if self.shown:
                b.must.append((self.shown[-1], False))
            self.shown.append(b)
        serial = {}
        for q in self.queues:
            items = [(x["ordinal"], x) for x in subs + ev["presents"] if x.get("queue") == q]
            items.sort(key=lambda t: t[0])
            last, at = None, None
            for ordinal, x in items:
                if at is not None and ordinal > at + 1:
                    self.lost |= f"work:{q}" in self.done  # a lane with a hole is not complete
                    a, z = self.blank("hole", q, (None, None), (None, None))
                    a.must += [(last, False)] if last else []
                    last = z
                at = ordinal
                if "end" in x:
                    shown = self.head[x["id"]]
                    if last:
                        shown.must.append((last, False))
                    elif f"work:{q}" not in self.done:
                        shown.any_wait = True
                else:
                    own = [s for s in spans if s.get("submission") == x["id"]]
                    made = [Box(s.get("id"), q, pair_of(s["start"]), pair_of(s["end"])) for s in own] or [Box(None, q)]
                    self.boxes += made
                    for k, b in enumerate(made):
                        b.name = b.name or (x["id"] if len(made) == 1 else f"{x['id']}#{k + 1}")
                        self.head[b.name] = self.tail[b.name] = b
                        if k:
                            b.must.append((made[k - 1], False))
                    self.head[x["id"]], self.tail[x["id"]] = made[0], made[-1]
                    serial.setdefault(q, []).extend((b, b) for b in made)
                    if last:
                        made[0].must.append((last, False))
                    last = made[-1]
        for c in ev.get("cpu", []):
            line = serial.setdefault(c["thread"], [])
            s, e = pair_of(c["start"]), pair_of(c["end"])
            if c["kind"] == "wait":
                a = self.add(c["id"], c["thread"], s, s, True)
                z = self.add(c["id"], c["thread"], e, e, True)
                self.head[c["id"]] = a
                z.must.append((a, False))
                z.idle = True
            else:
                a = z = self.add(c["id"], c["thread"], s, e)
            if line:
                a.must.append((line[-1][1], False))
            line.append((a, z))
        for u in ev.get("unknown", []):
            a, z = self.blank(u["id"], u["lane"], pair_of(u["start"]), pair_of(u["end"]))
            self.head[u["id"]], self.tail[u["id"]] = a, z
            for c, d in serial.get(u["lane"], []):
                ahead = c.s[1] is None or z.e[0] is None or z.e[0] <= c.s[1]
                behind = d.e[0] is None or a.s[1] is None or d.e[0] <= a.s[1]
                if ahead and behind:
                    c.anything = d.anything = True
                elif ahead:
                    c.must.append((z, False))
                else:
                    a.must.append((d, False))
            serial.setdefault(u["lane"], []).append((a, z))
        for w in ev.get("waits", []):
            box = self.lands(w["by"])
            box.idle = False
            self.fence(box, w)
        for g in ev.get("edges", []):
            box = self.lands(g["to"])
            box.idle = False
            box.must.append((self.tail[g["from"]], g.get("lag", False)))
        for r in ev.get("releases", []):
            box = self.lands(r["event"])
            if "decided" in r:
                box.decided = True
            else:
                box.timers.append((pair_of(r.get("at", [None, None])), r.get("clock", "cpu")))
        for b in self.boxes:
            b.anything = b.anything or b.idle
        self.settled = {self.lands(f[6:]) for f in self.done if f.startswith("event:")}
        for p in ev["presents"]:
            box, flown = self.head[p["id"]], p.get("flown")
            if isinstance(flown, dict):
                self.fence(box, flown)
            elif flown in self.tail:
                box.must.append((self.tail[flown], False))
            elif flown is not None:
                box.anything = True
            elif "queue" not in p and not ("waits:present" in self.done and any(
                    d.lane != "present" for d, _ in box.must)):
                box.any_wait = True

    def add(self, name, lane, s, e, instant=False):
        box = Box(name, lane, s, e, instant)
        self.boxes.append(box)
        self.head[name] = self.tail[name] = box
        return box

    def blank(self, name, lane, s, e):
        a, z = Box(name, lane, s, s, True), Box(name, lane, e, e, True)
        self.boxes += [a, z]
        a.anything = z.anything = True
        z.must.append((a, True))
        return a, z

    def lands(self, name):
        return self.tail[name] if self.tail[name].instant else self.head[name]

    def fence(self, box, wait):
        queue, name, value = wait["queue"], wait["fence"], wait["value"]
        known = sorted((g["value"], g["submission"]) for g in self.ev.get("signals", [])
                       if (g["queue"], g["fence"]) == (queue, name))
        reach = [g for v, g in known if v >= value]
        if reach and (known[len(known) - len(reach)][0] == value or f"signals:{queue}" in self.done):
            box.must.append((self.tail[reach[0]], False))
            return
        self.lost |= not reach and f"signals:{queue}" in self.done  # nothing in this file ever ends the wait
        if len(known) > len(reach):
            box.must.append((self.tail[known[len(known) - len(reach) - 1][1]], False))
        box.any_wait = True

    # ---- every assignment of times ----

    def clock_of(self, lane):
        row = self.ev.get("clocks", {}).get(lane)
        while row and "same_as" in row:
            lane = row["same_as"]
            row = self.ev["clocks"].get(lane)
        return lane if row or lane in self.queues else "cpu"

    def times(self):
        """Yield {box: (start, end)} on the common clock."""
        seen = [x for b in self.boxes for x in (*b.s, *b.e, *(t for w, _ in b.timers for t in w)) if x is not None]
        far = max(seen) + 2
        clocks = sorted({self.clock_of(b.lane) for b in self.boxes} | {
            self.clock_of(c) for b in self.boxes for _, c in b.timers})
        choices = []
        for c in clocks:
            ok = set(range(-far, far + 1)) if c != "cpu" else {0}
            for p in self.ev.get("clocks", {}).get(c, {}).get("pairs", []) if c != "cpu" else []:
                ok &= set(range(p["cpu"] - p["clock"] - p["err"], p["cpu"] - p["clock"] + p["err"] + 1))
            choices.append(sorted(ok))
        order = []
        if self.lost:
            return
        while len(order) < len(self.boxes):
            ready = [b for b in self.boxes if b not in order and all(d in order for d, _ in b.must)]
            if not ready:
                return
            order += ready
        begin = self.ev.get("start", 0)
        for shifts in product(*choices):
            move = dict(zip(clocks, shifts))

            def place(k, at):
                if k == len(order):
                    yield dict(at), move
                    return
                b, by = order[k], move[self.clock_of(order[k].lane)]
                low = max([begin] + [at[d][1] for d, _ in b.must])
                s0 = low if b.s[0] is None else max(low, b.s[0] + by)
                s1 = far if b.s[1] is None else b.s[1] + by
                for s in range(s0, s1 + 1):
                    e0 = s if b.e[0] is None else max(s, b.e[0] + by)
                    e1 = far if b.e[1] is None else b.e[1] + by
                    for e in range(e0, e1 + 1):
                        if b.instant and e != s:
                            break
                        at[b] = (s, e)
                        yield from place(k + 1, at)
                at.pop(b, None)

            yield from place(0, {})

    # ---- every set of causes ----

    def orders(self, at):
        """Orders in which events can cause later ones. Only instants at one time can swap places."""
        slots = {}
        for b in self.boxes:
            s, e = at[b]
            slots.setdefault((s, e > s), []).append(b)
        ways = []
        for (_, long), group in sorted(slots.items(), key=lambda kv: kv[0]):
            if long or len(group) == 1:
                ways.append([tuple(group)])
            else:
                ways.append([w for w in permutations(group) if all(
                    w.index(d) < w.index(b) for b in w for d, _ in b.must if d in w)])
        for way in product(*ways):
            yield [b for group in way for b in group]

    def starts(self, b, at, move, earlier, after):
        """Every start this box can have in the replay, over all sets of causes that fit what was seen."""
        s = at[b][0]
        base = self.ev.get("start", 0) * FINE
        pairs = {(base, base)}

        def with_cause(options, optional):
            nonlocal pairs
            new = set(pairs) if optional else set()
            for x, y in pairs:
                for seen, later in options:
                    new.add((max(x, seen), max(y, later)))
            pairs = new

        hidden = "lanes" not in self.done or any(f"work:{x}" not in self.done for x in self.lanes)
        known = b in self.settled and not b.anything
        waits = b.any_wait or not known and (b.anything or f"waits:{b.lane}" not in self.done)
        lags = not known and (b.anything or f"work:{b.lane}" not in self.done) or waits and hidden
        timers = lags or not known and f"releases:{b.lane}" not in self.done
        for d, lag in b.must:
            seen = at[d][1]
            with_cause([((seen + k) * FINE, after[d] + k * FINE) for k in (range(s - seen + 1) if lag else (0,))], False)
        for (first, last), clock in b.timers:
            by, begin = move[self.clock_of(clock)], self.ev.get("start", 0)
            # A release before the window start does what the window start does, whichever time it had.
            low = begin if first is None else first + by
            high = s if last is None else last + by
            with_cause([(r * FINE, r * FINE) for r in range(max(low, begin), min(high, s) + 1)]
                       or [(base, base)] * (high < begin), False)
        for d in earlier:
            seen = at[d][1]
            if seen > s:
                continue
            if lags:
                with_cause([((seen + k) * FINE, after[d] + k * FINE) for k in range(s - seen + 1)], True)
            elif waits and d.lane != b.lane:
                with_cause([(seen * FINE, after[d])], True)
        if timers:
            with_cause([(r * FINE, r * FINE) for r in range(s + 1)], True)
        delays = range(self.ev.get("latency", {}).get(b.lane, max(s - self.ev.get("start", 0), 0)) + 1)
        if b.decided:
            pairs = {(r * FINE, max(y, r * FINE)) for x, y in pairs for r in range(s + 1) if r * FINE >= x}
        steps, pacing = [(0, 0)], self.ev.get("pacing")
        if b.lane == "present" and pacing != "immediate":
            steps = [(pacing["period"], pacing["phase"])] if pacing else [(0, 0)] + [(p, s % p) for p in range(1, s + 1)]
        out = set()
        for period, phase in steps:
            up = (lambda x: x) if not period else (
                lambda x: -((phase * FINE - x) // (period * FINE)) * period * FINE + phase * FINE)
            out |= {up(y + k * FINE) for x, y in pairs for k in delays if up(x + k * FINE) == s * FINE}
        return out

    def outcomes(self, cut, percent, limit=None):
        """Every feasible (movement of each present) when the named events lose this part of their cost."""
        boxes = {b for name in cut for b in self.boxes if b.name == name and not b.instant}
        found, worlds, work = set(), 0, 0
        for tried, (at, move) in enumerate(self.times()):
            if limit and tried > limit:
                raise OverflowError("too many worlds")
            fits = False
            for order in self.orders(at):
                states = {()}
                for k, b in enumerate(order):
                    cost = (at[b][1] - at[b][0]) * (FINE - percent if b in boxes else FINE)
                    states = {(*t, s + cost) for t in states
                              for s in self.starts(b, at, move, order[:k], dict(zip(order, t)))}
                    work += len(states)
                    if limit and (len(states) > limit or work > 60 * limit):
                        raise OverflowError("too many worlds")
                fits = fits or bool(states)
                spots = [order.index(b) for b in self.shown]
                found |= {tuple(at[b][1] * FINE - t[i] for b, i in zip(self.shown, spots)) for t in states}
            worlds += fits
        return found, worlds
