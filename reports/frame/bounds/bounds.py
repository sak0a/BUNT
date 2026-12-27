"""Bound how much earlier a present could complete if one recorded cost shrank, from incomplete evidence.

Offline and read-only. README.md holds the input schema and the argument for each bound.
"""
import argparse
import json
from pathlib import Path
import sys

INF = float("inf")
UNIT = 100  # internal steps per input unit
CLASSES = ("waits", "work", "releases")
FIELDS = {
    "unit", "start", "pacing", "clocks", "latency", "submissions", "spans", "signals", "waits", "edges",
    "releases", "cpu", "presents", "unknown", "complete", "candidates",
}
UNREAD = [None, None]  # a time that was not recorded


class Refused(ValueError):
    """Malformed, repeated or contradictory evidence. `stalled` names an event nothing recorded explains."""

    def __init__(self, message, stalled=None):
        super().__init__(message)
        self.stalled = stalled


def need(ok, message, stalled=None):
    if not ok:
        raise Refused(message, stalled)


def whole(value, what):
    need(type(value) is int and abs(value) < 2**53, f"{what}: expected an integer")
    return value


def text(value, what):
    need(type(value) is str and value.strip() == value != "", f"{what}: expected a plain name")
    return value


def keys(row, required, optional, what):
    need(type(row) is dict, f"{what}: expected an object")
    need(required <= row.keys(), f"{what}: missing {', '.join(sorted(required - row.keys()))}")
    extra = row.keys() - required - optional
    need(not extra, f"{what}: unknown field {', '.join(sorted(map(str, extra)))}")


def window(value, what):
    """An exact time, or [earliest, latest] with null for an open side."""
    if type(value) is not list:
        return whole(value, what), value
    need(len(value) == 2, f"{what}: expected [earliest, latest]")
    low = -INF if value[0] is None else whole(value[0], what)
    high = INF if value[1] is None else whole(value[1], what)
    need(low <= high, f"{what}: earliest is after latest")
    return low, high


class Node:
    """One span with a fixed cost, or one instant (`point`) of a wait or an unknown span."""

    def __init__(self, index, name, lane, point=False, blind=False, frame=None):
        self.index, self.id, self.lane, self.point = index, name, lane, point
        self.blind = blind      # nothing is known about what it waited for
        self.unsure = False     # a direct dependency of this node is known to be unrecorded
        self.frame = frame      # the frame hint of the record, for display only
        self.start = self.end = (-INF, INF)
        self.after = {}         # predecessor index -> True when a fixed delay may follow it
        self.fixed = False      # a recorded external release, which no cost moves
        self.released = False   # an external release is known to have set this start


class Model:
    def __init__(self, evidence):
        self.nodes, self.first, self.last, self.groups = [], {}, {}, {}
        self.read(evidence)
        self.sort()
        self.solve()
        self.explain()

    # ---- evidence -> nodes and recorded dependencies ----

    def node(self, name, lane, **more):
        node = Node(len(self.nodes), name, lane, **more)
        self.nodes.append(node)
        return node

    def record(self, name, nodes):
        need(name not in self.first, f"repeated id {name}")
        self.first[name], self.last[name] = nodes[0], nodes[-1]

    def link(self, before, after, lag=False):
        need(before is not after, f"{after.id} depends on itself")
        after.after[before.index] = after.after.get(before.index, False) or lag

    def pair(self, name, lane, blind):
        """A wait or an unknown span: its begin, and an end that something else decides."""
        begin = self.node(name + " (begin)", lane, point=True, blind=blind)
        end = self.node(name, lane, point=True, blind=blind)
        self.link(begin, end, lag=blind)
        return begin, end

    def read(self, ev):
        need(type(ev) is dict and not ev.keys() - FIELDS, "evidence: expected an object with the documented fields")
        rows = {k: ev.get(k, []) for k in ("submissions", "spans", "signals", "waits", "edges", "releases",
                                           "cpu", "presents", "unknown", "complete")}
        for name, listed in rows.items():
            need(type(listed) is list, f"{name}: expected a list")
        self.unit = ev.get("unit")
        need(self.unit in ("us", "ticks"), "unit: expected us or ticks")
        self.origin = whole(ev.get("start", 0), "start") * UNIT
        self.pacing(ev.get("pacing"))
        self.presents, self.found, self.basis, self.latest = [], {}, {}, {}
        self.owner, self.opaque, self.dangling = {}, set(), []

        queued, spans = {}, {}
        for r in rows["submissions"]:
            keys(r, {"id", "queue", "ordinal"}, {"frame"}, "submission")
            order = queued.setdefault(text(r["queue"], "queue"), {})
            need(whole(r["ordinal"], "ordinal") not in order, f"repeated ordinal {r['ordinal']} on {r['queue']}")
            need(text(r["id"], "submission") not in spans, f"repeated id {r['id']}")
            order[r["ordinal"]], spans[r["id"]] = r, []
        for r in rows["presents"]:
            keys(r, {"id", "number", "end"}, {"start", "frame", "flown", "queue", "ordinal"}, "present")
            need(("queue" in r) == ("ordinal" in r), f"{r['id']}: a queue position needs queue and ordinal")
            if "queue" in r:
                order = queued.setdefault(text(r["queue"], "queue"), {})
                need(whole(r["ordinal"], "ordinal") not in order, f"repeated ordinal {r['ordinal']} on {r['queue']}")
                order[r["ordinal"]] = r
        threads = set()
        for r in rows["cpu"]:
            keys(r, {"id", "thread", "start", "end", "kind"}, {"frame"}, "cpu span")
            threads.add(text(r["thread"], "thread"))
        need(not threads & queued.keys() and "present" not in threads | queued.keys() and "cpu" not in queued,
             "queues, threads, present and the cpu clock need different names")
        self.queues = set(queued)
        self.lanes = threads | self.queues | {"present"}
        for r in rows["unknown"]:
            keys(r, {"id", "lane", "start", "end"}, set(), "unknown span")
            self.lanes.add(text(r["lane"], "lane"))
        self.complete = set()
        allowed = {"lanes"} | {f"{c}:{x}" for x in self.lanes for c in CLASSES} | {f"signals:{q}" for q in queued}
        for flag in rows["complete"]:
            need(type(flag) is str and (flag in allowed or flag.startswith("event:")),
                 f"complete: {flag!r} names no class of a lane in this file")
            need(flag not in self.complete, f"complete: repeated {flag}")
            self.complete.add(flag)
        self.clocks(ev.get("clocks", {}))
        listed = ev.get("latency", {})
        need(type(listed) is dict and listed.keys() <= self.lanes, "latency: expected lanes of this file")
        need(all(whole(v, "latency") >= 0 for v in listed.values()), "latency: negative")
        # The longest delay between the last cause of a start and the start. Unlimited where it is not given.
        self.latency = {lane: listed[lane] * UNIT if lane in listed else INF for lane in self.lanes}

        self.loose = set()
        for r in rows["spans"]:
            keys(r, {"start", "end"}, {"id", "submission", "queue"}, "span")
            if "submission" in r:
                need("queue" not in r and r["submission"] in spans, f"span of unknown submission {r['submission']}")
                spans[r["submission"]].append(r)
            else:
                # Time on a queue without a submission identity never joins the queue's order.
                need({"id", "queue"} <= r.keys() and r["queue"] in queued, "a span needs a submission, or an id and a queue")
                node = self.timed(self.node(text(r["id"], "span"), r["queue"], blind=True), r)
                self.record(r["id"], [node])
                self.loose.add(node.index)
                self.complete.discard(f"work:{r['queue']}")
        for r in sorted(rows["presents"], key=lambda r: whole(r["number"], "number")):
            node = self.node(text(r["id"], "present"), "present", frame=r.get("frame"))
            self.timed(node, {"start": UNREAD, **r})
            self.record(r["id"], [node])
            if self.presents:
                prior, number = self.presents[-1]
                need(number < r["number"], f"repeated present number {number}")
                need(number + 1 == r["number"] or "work:present" not in self.complete,
                     f"present {number + 1} is missing from a lane declared complete")
                self.link(prior, node)
            self.presents.append((node, r["number"]))
        need(self.presents, "no present to explain")
        for queue, order in sorted(queued.items()):
            self.queue(queue, order, spans)
        for r in rows["cpu"]:
            kind = r["kind"]
            need(kind in ("work", "wait"), f"{r['id']}: kind must be work or wait")
            name = text(r["id"], "cpu span")
            if kind == "wait":
                nodes = self.pair(name, r["thread"], False)
                nodes[0].start = nodes[0].end = self.at(r["thread"], r["start"], name)
                nodes[1].start = nodes[1].end = self.at(r["thread"], r["end"], name)
            else:
                nodes = [self.timed(self.node(name, r["thread"], frame=r.get("frame")), r)]
            self.record(name, nodes)
            line = self.groups.setdefault(r["thread"], [])
            if line:
                self.link(line[-1][1], nodes[0])
            line.append((nodes[0], nodes[-1]))
        for r in rows["unknown"]:
            self.gap(r)
        self.fences(rows)
        targeted = {self.first[r["by"]].index for r in rows["waits"]} | {
            self.first[r["to"]].index for r in rows["edges"]}
        for r in rows["cpu"]:
            if r["kind"] == "wait" and self.first[r["id"]].index not in targeted:
                self.last[r["id"]].blind = True
        self.known = set()
        for flag in self.complete:
            if flag.startswith("event:"):
                need(flag[6:] in self.first, f"complete: unknown event {flag[6:]}")
                self.known.add(self.target(flag[6:]).index)
        self.associate(rows["presents"])
        self.wanted(ev.get("candidates"))

    def pacing(self, value):
        self.grid = None    # (period, phase) of a display grid, None when a present never waits for one
        self.paced = value is not None
        if type(value) is dict:
            keys(value, {"period", "phase"}, set(), "pacing")
            need(whole(value["period"], "period") > 0, "pacing: period must be positive")
            self.grid = value["period"] * UNIT, whole(value["phase"], "phase") * UNIT
        else:
            need(value in (None, "immediate"), "pacing: expected immediate, a period and phase, or nothing")

    def clocks(self, listed):
        need(type(listed) is dict and listed.keys() <= self.lanes - {"cpu"}, "clocks: expected lanes of this file")
        self.clock, self.rate, self.drift, self.pairs, self.open = {"cpu": "cpu"}, {}, {}, {}, []
        for lane in self.lanes:
            row, seen, base = listed.get(lane), {lane}, lane
            while row and "same_as" in row:
                keys(row, {"same_as"}, set(), "clock")
                base = row["same_as"]
                need(base not in seen and (base == "cpu" or base in self.lanes), f"clock {lane}: bad same_as")
                seen.add(base)
                row = listed.get(base)
            self.clock[lane] = "cpu" if row is None and base not in self.queues else base
            if row is not None:
                keys(row, {"pairs", "drift_ppm"}, {"rate"}, "clock")
                rate = row.get("rate", [1, 1])
                need(type(rate) is list and len(rate) == 2 and all(type(x) is int and x > 0 for x in rate),
                     "clock: rate is [units, ticks]")
                need(0 <= whole(row["drift_ppm"], "drift_ppm") < 1_000_000, "clock: unusable drift bound")
                need(type(row["pairs"]) is list, "clock: pairs is a list")
                for p in row["pairs"]:
                    keys(p, {"clock", "cpu", "err"}, set(), "calibration pair")
                    need(whole(p["err"], "err") >= 0, "calibration pair: negative error")
                self.rate[base], self.drift[base] = rate, row["drift_ppm"]
                self.pairs[base] = [(whole(p["clock"], "clock"), whole(p["cpu"], "cpu"), p["err"]) for p in row["pairs"]]

    def at(self, lane, value, what):
        """A raw time window in internal steps of the lane's own clock, rounded outward."""
        up, down = self.rate.get(self.clock[lane], (1, 1))
        low, high = window(value, what)
        return (low if low == -INF else low * up * UNIT // down,
                high if high == INF else -(-high * up * UNIT // down))

    def timed(self, node, r):
        node.start, node.end = self.at(node.lane, r["start"], node.id), self.at(node.lane, r["end"], node.id)
        return node

    def queue(self, queue, order, spans):
        """Queue-local order is a recorded dependency. A hole in it is unrecorded work, never an idle queue.

        A present waits for what precedes it. Later work does not wait for the present unless an edge says so.
        """
        line = self.groups.setdefault(queue, [])
        previous = reached = latest = None
        for ordinal, r in sorted(order.items()):
            if reached is not None and ordinal != reached + 1:
                need(f"work:{queue}" not in self.complete,
                     f"ordinal {reached + 1} is missing from a lane declared complete, {queue}")
                lost = self.pair(f"{queue}#{reached + 1}..{ordinal - 1}", queue, True)
                if previous:
                    self.link(previous, lost[0])
                previous, latest = lost[1], None
            reached = ordinal
            if "end" in r:
                node = self.first[r["id"]]
                self.latest[r["id"]] = latest
                if previous:
                    self.link(previous, node)
                # Whatever ran before the first listed position is unrecorded too.
                node.unsure = previous is None and f"work:{queue}" not in self.complete
            else:
                nodes, own = [], spans[r["id"]]
                for i, s in enumerate(own or [{}]):
                    name = text(s.get("id", r["id"] if len(own) < 2 else f"{r['id']}#{i + 1}"), "span")
                    node = self.node(name, queue, frame=r.get("frame"))
                    if s:
                        self.timed(node, s)
                    if name != r["id"]:
                        self.record(name, [node])
                    if previous:
                        self.link(previous, node)
                    nodes.append(node)
                    line.append((node, node))
                    self.owner[node.index] = r["id"]
                    previous = latest = node
                self.record(r["id"], nodes)

    def gap(self, r):
        """An explicit unknown span. Its lane is serial, so it links to work it can only precede or only follow."""
        name, lane = text(r["id"], "unknown span"), r["lane"]
        begin, end = self.pair(name, lane, True)
        begin.start = begin.end = self.at(lane, r["start"], name)
        end.start = end.end = self.at(lane, r["end"], name)
        self.record(name, [begin, end])
        self.opaque.add(name)
        for a, b in self.groups.setdefault(lane, []):
            first, last = end.end[0] <= a.start[1], b.end[0] <= begin.start[1]
            need(first or last, f"{name} overlaps {b.id} on the same lane")
            if first and last:
                a.blind = b.blind = True
            elif first:
                self.link(end, a)
            else:
                self.link(b, begin)
        self.groups[lane].append((begin, end))

    def fences(self, rows):
        self.signals = {}
        for r in rows["signals"]:
            keys(r, {"queue", "fence", "value", "submission"}, set(), "signal")
            node = self.last.get(r["submission"])
            need(node and node.lane == r["queue"], f"signal by unknown submission {r['submission']}")
            values = self.signals.setdefault((r["queue"], text(r["fence"], "fence")), {})
            need(whole(r["value"], "value") not in values,
                 f"repeated signal {r['value']} of fence {r['fence']} on {r['queue']}")
            values[r["value"]] = node
        for (queue, fence), values in self.signals.items():
            place = [self.groups[queue].index((n, n)) for _, n in sorted(values.items())]
            need(place == sorted(place), f"values of fence {fence} on {queue} go against its order")
        seen = set()
        for r in rows["waits"]:
            keys(r, {"by", "queue", "fence", "value"}, {"satisfied"}, "wait")
            key = r["by"], r["queue"], text(r["fence"], "fence"), whole(r["value"], "value")
            need(r["by"] in self.first and r["queue"] in self.queues, f"wait by unknown event or queue {r['by']}")
            need(key not in seen, f"repeated wait of {r['by']}")
            seen.add(key)
            # A wait that was already satisfied is still a dependency once other costs change.
            self.await_(self.target(r["by"]), r)
        for r in rows["edges"]:
            keys(r, {"from", "to"}, {"lag"}, "edge")
            need(r["from"] in self.last and r["to"] in self.first, f"edge names an unknown event: {r['from']}, {r['to']}")
            need(("edge", r["from"], r["to"]) not in seen, f"repeated edge {r['from']} to {r['to']}")
            seen.add(("edge", r["from"], r["to"]))
            need(type(r.get("lag", False)) is bool, "edge: lag is true or false")
            self.link(self.last[r["from"]], self.target(r["to"]), r.get("lag", False))
        for r in rows["releases"]:
            keys(r, {"event"}, {"at", "clock", "decided"}, "release")
            need(r["event"] in self.first, f"release of unknown event {r['event']}")
            node = self.target(r["event"])
            need(("release", r["event"]) not in seen, f"repeated release of {r['event']}")
            seen.add(("release", r["event"]))
            need(("at" in r) == ("clock" in r), "release: a time needs the clock that read it, cpu or a lane")
            need(r.get("decided", True) is True and not ("decided" in r and "at" in r),
                 "release: decided is true, without a time, or left out")
            if "decided" in r:
                node.released = True
                continue
            lane = r.get("clock", "cpu")
            need(lane in self.clock, f"release: unknown clock {lane}")
            point = self.node(r["event"] + " (release)", lane, point=True)
            point.start = point.end = self.at(lane, r.get("at", UNREAD), "release")
            point.fixed = True
            self.link(point, node)

    def target(self, name):
        """Where a dependency lands: the start of work, or the end of a wait."""
        first, last = self.first[name], self.last[name]
        need(name not in self.opaque, f"{name} is unknown, it takes no recorded dependency")
        return last if last.point else first

    def await_(self, node, r):
        """The first signal at or above a value satisfies it. Return whether that signal is known."""
        queue, fence, value = r["queue"], r["fence"], r["value"]
        values = self.signals.get((queue, fence), {})
        above = min((v for v in values if v >= value), default=None)
        if value in values or f"signals:{queue}" in self.complete:
            need(above is not None, f"{node.id} waits for {queue} {fence} {value}, which nothing signals")
            self.link(values[above], node)
            return values[above]
        # The signal is unrecorded. Queue order still puts it behind the last lower one.
        below = max((v for v in values if v < value), default=None)
        if below is not None:
            self.link(values[below], node)
        node.unsure = True
        self.dangling.append((node.id, queue, fence, value))
        return None

    # ---- association: identity, queue order and recorded edges create one, nearness never does ----

    def associate(self, rows):
        """The last submission each present showed, or None where no recorded fact names one."""
        self.frames, self.within = {}, {}
        for r in rows:
            name, node, flown, found = r["id"], self.first[r["id"]], r.get("flown"), None
            self.frames[name] = r.get("frame")
            if type(flown) is dict:
                keys(flown, {"queue", "fence", "value"}, set(), "flown")
                need(flown["queue"] in self.queues, "flown: unknown queue")
                text(flown["fence"], "fence"), whole(flown["value"], "value")
                self.within[name] = flown["queue"]
                found = self.await_(node, flown)
                self.basis[name] = "identity"
            elif flown is not None:
                found = self.last.get(text(flown, "flown"))
                need(found is None or found.index in self.owner, f"flown: {flown} is not a submission")
                if found:
                    self.link(found, node)
                node.blind = node.blind or not found
                self.basis[name] = "identity"
            elif "queue" in r:
                found, self.basis[name] = self.latest[name], "queue order"
            elif "waits:present" in self.complete and any(self.nodes[i].lane != "present" for i in node.after):
                found, self.basis[name] = node, "recorded edges"
            else:
                node.unsure = True
            self.found[name] = found
        if not self.queues:
            self.owner = {n.index: n.id for n in self.nodes if not n.point and n.lane != "present"}

    def wanted(self, listed):
        work = [n for n in self.nodes if not n.point]
        if listed is None:
            listed = [n.id for n in work if n.lane != "present"]
        need(type(listed) is list, "candidates: expected a list")
        self.candidates = {}
        for c in listed:
            name, events = c, [c]
            if type(c) is dict:
                keys(c, {"id", "events"}, set(), "candidate")
                name, events = text(c["id"], "candidate"), c["events"]
            need(type(name) is str and name not in self.candidates, f"repeated candidate {name}")
            chosen = set()
            for e in events:
                need(e in self.first, f"candidate {e} is not in this file")
                a, b = self.first[e], self.last[e]
                need(not b.point, f"candidate {e} has no cost of its own that is known")
                line = [n for n, _ in self.groups.get(a.lane, [])]
                chosen |= {n.index for n in line[line.index(a):line.index(b) + 1]} if a is not b else {a.index}
            need(chosen, f"candidate {name} is empty")
            self.candidates[name] = chosen

    # ---- timestamps, clocks and order as difference constraints ----

    def sort(self):
        """Certain predecessors of every node. Refuses a cycle of recorded dependencies."""
        waiting = {n.index: set(n.after) for n in self.nodes}
        self.before = {}
        while waiting:
            ready = [i for i, left in waiting.items() if not left]
            need(ready, "recorded dependencies form a cycle near " + self.nodes[min(waiting)].id)
            for i in ready:
                self.before[i] = set(self.nodes[i].after).union(*(self.before[d] for d in self.nodes[i].after))
                del waiting[i]
            for left in waiting.values():
                left.difference_update(ready)

    def has(self, node, kind):
        """Whether every cause of this kind is on record for the node's start."""
        return not node.blind and (f"{kind}:{node.lane}" in self.complete or node.index in self.known)

    def full(self, node):
        return not node.unsure and all(self.has(node, c) for c in CLASSES)

    def stepped(self, node):
        """Whether a display grid may round this start up."""
        return node.lane == "present" and not node.fixed and (self.grid is not None or not self.paced)

    def reach(self, node):
        """How long before this start its last cause can have ended, with no hidden work in between."""
        if self.stepped(node):
            return self.latency[node.lane] + self.grid[0] - 1 if self.grid else INF
        return self.latency[node.lane]

    def solve(self):
        """Shortest paths over difference constraints give the tightest range of every time difference."""
        n = 2 * len(self.nodes) + 1
        need(n <= 601, "more than 300 events, cut the window to the presents of interest")
        d = self.d = [[INF] * n for _ in range(n)]
        for i in range(n):
            d[i][i] = 0

        def most(a, b, value):  # time b minus time a is at most value
            d[a][b] = min(d[a][b], value)

        stamps = {}
        for node in self.nodes:
            s, t = self.vars(node)
            most(t, s, 0)
            if node.point:
                most(s, t, 0)
            if not node.fixed:  # an outside release may lie before the window
                most(s, 0, -self.origin)
            for p in node.after:
                most(s, self.vars(self.nodes[p])[1], 0)
            for var, (low, high) in ((s, node.start), (t, node.end)):
                stamps.setdefault(self.clock[node.lane], []).append((var, low, high))
        for clock, listed in stamps.items():
            if clock == "cpu":
                for var, low, high in listed:
                    most(0, var, high)
                    most(var, 0, -low)
                continue
            ppm = self.drift.get(clock, 0)
            up, down = self.rate.get(clock, (1, 1))
            known = [x for _, low, high in listed for x in (low, high) if abs(x) < INF]
            read = [raw * up * UNIT // down for raw, _, _ in self.pairs.get(clock, ())]
            if read and known and not min(read) <= min(known) <= max(known) <= max(read):
                self.open.append(clock)
            for raw, cpu, err in self.pairs.get(clock, ()):
                x, y = raw * up * UNIT // down, -(-raw * up * UNIT // down)
                for var, low, high in listed:
                    if high < INF:
                        most(0, var, cpu * UNIT + high - x + err * UNIT + slip(ppm, high - x, high - y))
                    if low > -INF:
                        most(var, 0, -(cpu * UNIT + low - y - err * UNIT) + slip(ppm, low - x, low - y))
            for a, low, _ in listed:
                if low > -INF:
                    for b, _, high in listed:
                        if high < INF:
                            most(a, b, high - low + slip(ppm, high - low))
        for k in range(n):
            via = d[k]
            for i in range(n):
                step = d[i][k]
                if step < INF:
                    d[i] = [x if x <= step + y else step + y for x, y in zip(d[i], via)]
            for i in range(n):
                if d[i][i] < 0:
                    name = self.nodes[(i - 1) // 2].id if i else "the window start"
                    raise Refused(f"times, calibration and recorded dependencies contradict each other near {name}")

        while any([self.settle(v) for v in self.nodes if self.full(v) and not v.fixed and not v.released]):
            pass

    def settle(self, v):
        """With every cause on record one of them ends within reach of the start. Return whether a range shrank."""
        s, d, reach = self.vars(v)[0], self.d, self.reach(v)
        causes = [(self.vars(self.nodes[i])[1], 0, lag) for i, lag in v.after.items()]
        if all(self.nodes[i].fixed for i in v.after):
            causes.append((0, self.origin, False))
        near = [0 if lag else -d[s][x] - at for x, at, lag in causes]
        if min(near) > reach:
            raise Refused(f"nothing recorded explains the start of {v.id}, on a lane declared complete", v.id)
        left = [c for c, gap in zip(causes, near) if gap <= reach]
        x, at, lag = left[0]
        if len(left) > 1 or lag or d[x][s] <= at + reach:
            return False
        for i, row in enumerate(d):
            step = row[x] + at + reach
            if step < INF:
                d[i] = [a if a <= step + b else step + b for a, b in zip(row, d[s])]
        return True

    @staticmethod
    def vars(node):
        return 1 + 2 * node.index, 2 + 2 * node.index

    def apart(self, before, after):
        """Smallest and largest feasible start of `after` minus end of `before`."""
        t, s = self.vars(before)[1], self.vars(after)[0]
        return -self.d[s][t], self.d[t][s]

    def cost(self, node):
        s, t = self.vars(node)
        return max(0, -self.d[t][s]), self.d[s][t]

    # ---- what each start may have waited for ----

    def explain(self):
        """Per node: recorded limits, causes that may have decided its start, and all that may hold it."""
        hidden = "lanes" not in self.complete or any(f"work:{x}" not in self.complete for x in self.lanes)
        after = {n.index: set() for n in self.nodes}
        for i, before in self.before.items():
            for u in before:
                after[u].add(i)
        self.rules = []
        for v in self.nodes:
            if v.fixed:
                self.rules.append(([], {}, [], 0, 0))
                continue
            direct = not self.has(v, "waits") or v.unsure
            lagged = not self.has(v, "work") or direct and hidden
            fixed = not self.has(v, "releases") or lagged
            late, reach, stepped, d = self.latency[v.lane], self.reach(v), self.stepped(v), self.d
            sure, hold, binds = [], [], {}
            ends = [self.vars(self.nodes[i])[1] for i in v.after]
            # With every cause on record the last one is among them, however late the start followed it.
            listed = self.full(v) and not stepped and not any(v.after.values())

            def least(x, at, near):
                """Least time from a cause to the last one, which is no earlier than any recorded cause."""
                return max([0, near - late] + [-at - d[k][x] for k in ends if reach])

            for i, lag in v.after.items():
                (near, far), x = self.apart(self.nodes[i], v), self.vars(self.nodes[i])[1]
                if listed:
                    far = min(far, max(d[x][k] for k in ends))
                sure.append((i, far))
                hold.append((i, 0 if lag else least(x, 0, near)))
                if lag or near <= reach and not least(x, 0, -INF):
                    binds[i] = far
            for u in self.nodes:
                (near, far), x = self.apart(u, v), self.vars(u)[1]
                if u is v or u.fixed or u.index in after[v.index] or far < 0:
                    continue
                if lagged or direct and u.lane != v.lane:
                    hold.append((u.index, 0 if lagged else least(x, 0, near)))
                    if lagged or near <= reach and not least(x, 0, -INF):
                        binds[u.index] = far
            s = self.vars(v)[0]
            early, latest = -d[s][0] - self.origin, d[0][s] - self.origin
            need(binds or fixed or v.released or early <= reach,
                 f"nothing in this file can explain the start of {v.id}", v.id)
            cap, floor = (0, 0) if v.released else (latest, 0 if fixed else least(0, self.origin, early))
            if stepped and self.grid and latest < INF:
                step, phase = self.grid
                need((d[0][s] - phase) // step * step + phase >= -d[s][0], f"{v.id} is off the display grid")
            self.rules.append((sure, binds, hold, cap, floor))

    # ---- the two recursions ----

    def shift(self, cut, percent):
        """Least and most each node's end can move earlier when the events in `cut` lose `percent` of their cost."""
        count = len(self.nodes)
        less, more = [0] * count, [0] * count
        for i in cut:
            least, most = self.cost(self.nodes[i])
            less[i], more[i] = least * percent // 100, most if most == INF else -(-most * percent // 100)
        # A node that every other cut event depends on cannot be moved by them.
        still = {n.index for n in self.nodes if all(i == n.index or n.index in self.before[i] for i in cut)}

        def step(move):
            return move // self.grid[0] * self.grid[0] if self.grid and move < INF else move

        high = [0] * count
        for _ in range(count + 1):
            new = list(more)
            for v, (sure, binds, _, cap, _) in zip(self.nodes, self.rules):
                if v.index in still:
                    continue
                # Rounding up to a display grid can turn any movement of the last cause into whole steps.
                move = max((high[u] + (far if self.stepped(v) else 0) for u, far in binds.items() if high[u]), default=0)
                move = min([move, cap] + [far + high[u] for u, far in sure])
                new[v.index] += step(move) if self.stepped(v) else move
            if new == high:
                break
            high = new
        low = [INF] * count
        for _ in range(count + 1):
            new = list(less)
            for v, (_, _, hold, _, floor) in zip(self.nodes, self.rules):
                if v.index in still:
                    continue
                move = min([floor] + [near + low[u] for u, near in hold])
                if self.stepped(v):
                    move = step(move) if self.grid else 0
                new[v.index] += move
            if new == low:
                break
            low = new
        for n, a, b in zip(self.nodes, low, high):
            need(a <= b, f"no timeline fits: {n.id} would have to move by at least {plain(a)} and at most {plain(b)}")
        return low, high, more


def slip(ppm, *spans):
    return -(-max(abs(x) for x in spans) * ppm // 1_000_000) if ppm else 0


# ---- results ----

def plain(value):
    """Internal steps as a number in the input unit, null when nothing limits it."""
    if value in (INF, -INF):
        return None
    return value // UNIT if value % UNIT == 0 else value / UNIT


def joined(model, position):
    """How one present joins to submissions, and what that rests on."""
    node, _ = model.presents[position]
    found, basis = model.found[node.id], model.basis.get(node.id)
    out = {"present": node.id, "basis": basis or "none"}
    ids = model.owner
    if found is None:
        # Order and time can only rule submissions out. Whatever is left stays a set of candidates.
        left = []
        if basis != "queue order" and not node.blind:
            left = list(dict.fromkeys(
                ids[n.index] for n in model.nodes if n.index in ids and node.index not in model.before[n.index]
                and n.lane == model.within.get(node.id, n.lane) and model.apart(n, node)[1] >= 0))
        return dict(out, kind="ambiguous" if left else "missing", candidates=left)
    behind = model.before[node.index]
    earlier = model.before[model.presents[position - 1][0].index] if position else set()
    new = list(dict.fromkeys(ids[i] for i in sorted(behind - earlier) if i in ids))
    frame = model.frames[node.id]
    hints = {ids[n.index]: n.frame for n in model.nodes if n.index in ids}
    old = [x for x in new if None not in (frame, hints[x]) and hints[x] < frame]
    last = ids.get(found.index, new[-1] if new else None)
    # One unrecorded wait anywhere behind the present can add submissions, or move some to an earlier present.
    whole = all(n.fixed or not n.unsure and model.has(n, "waits") and model.has(n, "work")
                for n in (model.nodes[i] for i in behind | {node.index}))
    kind = ("delayed" if not new or last in old else "partly known" if not whole else
            "one-to-one" if len(new) == 1 else "many-to-one")
    out.update(kind=kind, last=last, submissions=new, whole=whole, from_earlier_frames=old)
    if not position:
        out["note"] = "first present in the file, so the set starts at the window edge"
    return out


def judge(low, high, own, attributed):
    if not attributed:
        return "unattributed"
    if high == 0:
        return "hidden"
    if low > 0:
        return "exposed"
    return "bounded" if high < own else "unknown"


def analyze(evidence, cuts=(100, 10)):
    """Every candidate against every present, one cost at a time. Nothing here may be added up."""
    model = Model(evidence)
    joins = [joined(model, i) for i in range(len(model.presents))]
    rows = []
    for name, cut in model.candidates.items():
        beside = [u.id for u in model.nodes if not u.point and u.lane in model.queues and any(
            u.lane != e.lane and model.apart(e, u)[0] < 0 and model.apart(u, e)[0] < 0
            for e in (model.nodes[c] for c in cut))]
        for percent in cuts:
            low, high, own = model.shift(cut, percent)
            for i, (p, _) in enumerate(model.presents):
                a, b = low[p.index], high[p.index]
                known = joins[i]["kind"] != "missing" and not cut <= model.loose
                row = {"present": p.id, "candidate": name, "cut_percent": percent,
                       "earlier": [plain(a), plain(b)],
                       "status": judge(a, b, sum(own[c] for c in cut), known), "may_overlap": beside}
                if i:
                    q = model.presents[i - 1][0].index
                    row["interval_shorter"] = [plain(a - high[q]), plain(b - low[q])]
                rows.append(row)
    notes = [f"no clock pair on both sides of the times of {c}, so a clock step would go unseen" for c in model.open]
    return {"kind": "bounds under fixed costs and dependencies, one change at a time; not a frame-rate estimate",
            "unit": model.unit, "notes": notes, "presents": joins, "exposure": rows}


def once(pairs):
    out = dict(pairs)
    need(len(out) == len(pairs), "repeated key in JSON")
    return out


def load(path):
    if not path.is_file() and not path.is_absolute() and (Path(__file__).parent / path).is_file():
        path = Path(__file__).parent / path
    return json.loads(path.read_text(encoding="utf-8-sig"), object_pairs_hook=once)


def show(result):
    side = lambda v: "?" if v is None else f"{v:g}"
    span = lambda r: "[{}, {}]".format(*map(side, r)) if r else "-"
    lines = [result["kind"]] + ["note: " + n for n in result["notes"]]
    for j in result["presents"]:
        names = j.get("submissions", j.get("candidates"))
        lines.append(f"{j['present']}: {j['kind']} by {j['basis']}" + (f", {' '.join(names)}" if names else ""))
    lines.append(f"{'present':9}{'candidate':16}{'status':14}{'earlier, cost gone':22}{'earlier, 10% less':20}"
                 f"interval shorter, cost gone   [{result['unit']}]")
    rows = {(r["present"], r["candidate"], r["cut_percent"]): r for r in result["exposure"]}
    for (p, c, percent), r in sorted(rows.items(), key=lambda kv: [j["present"] for j in result["presents"]].index(kv[0][0])):
        if percent == 100:
            tenth = rows.get((p, c, 10), {})
            lines.append(f"{p:9}{c:16}{r['status']:14}{span(r['earlier']):22}{span(tenth.get('earlier')):20}"
                         f"{span(r.get('interval_shorter'))}")
    quiet = []
    for r in result.get("facts", ()):
        if r["decides"] or r["swaps"]:
            lines.append(f"{r['fact']}: could decide {'; '.join(r['decides']) or 'nothing'}"
                         + (", could swap the top two of " + " ".join(r["swaps"]) if r["swaps"] else ""))
        else:
            quiet.append(r["fact"])
    if quiet:
        lines.append("no effect found for " + ", ".join(quiet))
    for r in result.get("needs", ()):
        lines.append(f"{r['present']} {r['candidate']} needs {', '.join(r['facts'])}" + ("" if r["enough"] else " and more"))
    return "\n".join(lines)


def main():
    import adapters
    import facts
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("file", type=Path, help="evidence, an exposure.py event list, or an engine log with --trace")
    cli.add_argument("--trace", action="store_true", help="read `frame trace` rows of an engine log")
    cli.add_argument("--run", action="store_true", help="read a drive run folder, rows matched by frame_tails.py")
    cli.add_argument("--evidence", type=Path, help="folder holding exposure.py and triage.py")
    cli.add_argument("--tails", type=Path, help="path of frame_tails.py")
    cli.add_argument("--no-facts", action="store_true", help="skip the search for deciding facts")
    cli.add_argument("--json", action="store_true")
    args = cli.parse_args()
    try:
        if args.run or args.trace:
            print(json.dumps(adapters.run_report(args.file, args.tails) if args.run else
                             adapters.trace_report(args.file, args.evidence), indent=2))
            return
        evidence = load(args.file)
        if type(evidence) is list or "events" in evidence:
            evidence = adapters.checked(evidence, args.evidence)
        result = analyze(evidence)
        if not args.no_facts:
            if len(Model(evidence).nodes) > 40:
                print("note: more than 40 events, cut the window to search for deciding facts", file=sys.stderr)
            else:
                result.update(facts.search(evidence))
    except (OSError, ValueError, TypeError, KeyError) as exc:
        cli.error(f"{type(exc).__name__}: {exc}")
    print(json.dumps(result, indent=2) if args.json else show(result))


if __name__ == "__main__":
    main()
