"""Reuse the tools of the companion drafts and turn what they read into evidence for bounds.py."""
import hashlib
from pathlib import Path
import subprocess
import sys
import types

import bounds
from facts import FIELDS

ROOT = Path(__file__).resolve().parents[3]
# name: tested commit, repository path, blob id of the tested file
PINS = {
    "exposure.py": ("a3ec1d47a8d3ea703cb892ba64a87563d4d40284", "reports/frame/evidence/exposure.py",
                    "3b7707f58182c440664f01d56fa45c6e00fae618"),
    "triage.py": ("a3ec1d47a8d3ea703cb892ba64a87563d4d40284", "reports/frame/evidence/triage.py",
                  "b1dbf9ade48e563f8666890d4d446726eca042e3"),
    "frame_tails.py": ("36385fd95ab0ee57e5955160eb60dc8c38b66cc3", "tools/frame_tails.py",
                       "94caad39b5b9bf05b14d551e21647831ea15be3a"),
    "schedule.py": ("bef65d09b43b67322d9be53414764c8d5e77ad64", "reports/frame/flight/schedule.py",
                    "2068d9faff2c738f388c5d62b269e9372266c9f2"),
}


def blob(data):
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def companion(name, path=None, root=ROOT):
    """A companion tool from an explicit path, the checkout, or its pinned commit, in that order."""
    commit, place, tested = PINS[name]
    path = Path(path) if path else root / place
    explicit = path != root / place
    if path.is_file():
        data = path.read_bytes().replace(b"\r\n", b"\n")
        if blob(data) != tested:
            print(f"note: {name} differs from the tested version in {commit[:7]}", file=sys.stderr)
    elif explicit:
        raise ValueError(f"no {name} at the given path")
    else:
        try:
            got = subprocess.run(["git", "-C", str(root), "show", f"{commit}:{place}"], capture_output=True)
        except OSError:
            got = None
        if got is None or got.returncode:
            raise ValueError(f"{name} is not on this branch. Run `git fetch origin {commit}`, "
                             "or pass --evidence FOLDER or --tails FILE")
        data = got.stdout
        if blob(data) != tested:
            raise ValueError(f"{name} from {commit[:7]} is not the tested file")
    module = types.ModuleType("companion_" + name[:-3])
    sys.modules[module.__name__] = module
    exec(compile(data, name, "exec"), module.__dict__)
    return module


# ---- complete graphs, as exposure.py reads them ----

def from_events(source):
    """The event list of exposure.py as evidence with every class declared complete."""
    rows, unit = (source, "ticks") if type(source) is list else (source["events"], source["unit"])
    names, spans, presents, edges = {}, [], [], []
    for r in rows:
        names.setdefault(r["name"], []).append(r["id"])
        times = {"start": r["start"], "end": r["end"], "frame": r["frame"]}
        if r["name"] == "present":
            presents.append(dict(times, id=r["id"], number=r["frame"]))
        else:
            spans.append(dict(times, id=r["id"], thread="lane " + r["lane"], kind="work"))
        edges += [{"from": d, "to": r["id"]} for d in r["deps"]]
    lanes = {s["thread"] for s in spans} | {"present"}
    return {"unit": unit, "pacing": "immediate", "latency": dict.fromkeys(sorted(lanes), 0),
            "cpu": spans, "presents": presents, "edges": edges,
            "complete": ["lanes"] + [f"{c}:{x}" for x in sorted(lanes) for c in bounds.CLASSES],
            "candidates": [{"id": n, "events": ids} for n, ids in sorted(names.items())]}


def disagreements(source, exposure, analyze=bounds.analyze):
    """Every present and named cost where the bounds differ from exposure.py's replay. Empty when they agree."""
    exposure.report(source)
    rows = source if type(source) is list else source["events"]
    wrong, seen, place = [], 0, {r["id"]: r["frame"] for r in rows}
    before = exposure.replay(rows)[0]
    for got in analyze(from_events(source))["exposure"]:
        frame = place[got["present"]]
        after = exposure.replay(rows, got["candidate"], got["cut_percent"])[0]
        want = (before[frame - 1] - after[frame - 1]) / 100
        seen += 1
        if got["earlier"] != [want, want]:
            wrong.append((got["present"], got["candidate"], got["cut_percent"], got["earlier"], want))
    return wrong, seen


def checked(source, folder=None):
    exposure = companion("exposure.py", folder and Path(folder) / "exposure.py")
    wrong, seen = disagreements(source, exposure)
    if wrong:
        raise ValueError(f"bounds and exposure.py disagree: {wrong[0]}")
    print(f"note: equal to exposure.py on all {seen} values", file=sys.stderr)
    return from_events(source)


# ---- `frame trace` rows, the only per-interval record of a normal log ----

WHY = {
    "prepare": "summed over submissions and threads, any of which may serve another frame",
    "gpu_wait": "CPU sleep charged when a wait ends, from any thread, not GPU time",
    "pipeline_max": "one job's length, no start and no waiting submission",
    "residency": "summed CPU work, no start and no consumer",
    "present": "on the deferred path the previous present's call",
    "pacing_hold": "summed holds, no start",
    "storage": "summed background work, no start and no consumer",
}
SUPPORTS = ("interval length between two meter samples", "whether a row is missing next to it",
            "whether exactly one base present was counted")


def row_evidence(row, previous=None):
    """All that one row, and the row right before it, say in terms of the model: presents without submissions."""
    presents = [{"id": "present", "number": 2, "frame": row["frame"], "end": row["interval_us"]}]
    if previous and previous["frame"] + 1 == row["frame"] and not row["skipped"]:
        presents.insert(0, {"id": "previous", "number": 1, "frame": previous["frame"], "end": 0})
    return {"unit": "us", "presents": presents}


def row_report(row, triage, previous=None):
    join = bounds.analyze(row_evidence(row, previous))["presents"][-1]
    signals = [{"signal": name, "us": us, "status": "unattributed", "earlier": [0, None],
                "why": WHY.get(name, "one stage summed over submissions")}
               for name, us in triage.signal_values(row).items() if us]
    return {"frame_token": row["frame"], "interval_us": row["interval_us"], "association": join["kind"],
            "one_base_present": row["base_presents"] == 1, "signals": signals}


def summary(reports, **more):
    return dict(kind="what these rows support by themselves; no event can be placed, so no exposure is bounded",
                supports=SUPPORTS, missing={k: v for k, v in FIELDS.items() if k not in ("time", "cause")},
                rows=reports, **more)


def trace_report(path, folder=None, most=8):
    triage = companion("triage.py", folder and Path(folder) / "triage.py")
    rows = triage.read_trace(path)
    before = dict(zip(range(1, len(rows)), rows))
    worst = sorted(range(len(rows)), key=lambda i: -rows[i]["interval_us"])[:most]
    return summary([row_report(rows[i], triage, before.get(i)) for i in worst], read=len(rows))


def run_report(folder, tails=None, band="1%"):
    """A drive run read and matched by frame_tails.py. A match names a frame token, never a submission."""
    tool = companion("frame_tails.py", tails)
    run = tool.read(Path(folder), 100)
    slow = tool.tails(run, band)
    reports = []
    for f in slow:
        row = f.get("row")
        reports.append({"lap": f["lap"], "interval_us": f["us"], "trace_row": "matched by frame_tails.py" if row else "none",
                        "frame_token": row["frame"] if row else None, "association": "missing",
                        "signal": tool.signal(row)[0] if row else None})
    return summary(reports, matched=sum(r["trace_row"] != "none" for r in reports), slowest=band)
