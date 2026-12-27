"""Prints the derived tables and writes the two example reports. Synthetic throughout."""
import json
import math
import sys
from pathlib import Path
from statistics import median

from . import SYNTHETIC, pipeline, policy, report, stats, synth
from .synth import Scenario

QUIET = dict(presentation_mode_changes=0, occluded_ms=0, external_cpu_pct=2.0, external_gpu_pct=0.0)
BG = dict(gate_armed=True, unfocused_ms=229_000)


def run(**kw):
    signals = dict(QUIET)
    signals.update(kw.pop("signals", {}))
    ev = synth.build(Scenario(signals=signals, **kw))
    return ev, pipeline.evaluate(ev)


def main(out):
    print(f"*** {SYNTHETIC} ***\n")
    print("1. What an operator action adds, per setup (derived from policy.decide)")
    print(f"{'action':34}{'evidence':11}{'controlled today':18}{'controlled + gate':19}{'background + gate'}")
    for r in policy.action_table():
        print(f"{r['action']:34}{r['evidence']:11}{r['controlled_today']:18}{r['controlled_gated']:19}{r['background_gated']}".rstrip())

    print("\n2. Decisions that change against the watcher at 703aff4 (same synthetic evidence)")
    cases = [
        ("clean controlled run", dict(name="clean")),
        ("mouse moved, background, gate armed", dict(name="mouse", mode=policy.BACKGROUND, signals=dict(BG, input_suppressed=140))),
        ("mouse reached the title, controlled", dict(name="reached", signals=dict(input_reached=40))),
        ("camera left the route", dict(name="drift", viewport="invalid", signals=dict(viewport_valid=False, camera_mismatches=3))),
        ("40 frames missing from the log", dict(name="lost40", engine_lost=(100, 40))),
        ("5 frames missing, capture present", dict(name="lost5", engine_lost=(100, 5), capture=True)),
        ("second session, its log is newer", dict(name="foreign", process="second_session", logs="foreign_newer")),
        ("only a stale log and marker", dict(name="stale", logs="stale_only", done="stale")),
        ("done file written by a stop", dict(name="false", done="stop")),
        ("focus left, no cap, controlled", dict(name="focus", signals=dict(focus_lost=1, unfocused_ms=30_000))),
        ("focus left, 15 fps cap engaged", dict(name="cap", throttle=(80, 110, 15), signals=dict(focus_lost=1, unfocused_ms=30_000, background_cap_ms=30_000, background_cap_configured=True))),
        ("other program used the GPU", dict(name="gpu", cap_fps=0, contention=(60, 180, 1.25), signals=dict(external_gpu_pct=22.0))),
        ("same, background exploration", dict(name="gpu", cap_fps=0, mode=policy.BACKGROUND, contention=(60, 180, 1.25), signals=dict(BG, external_gpu_pct=22.0))),
        ("operator stopped the run", dict(name="aborted", lap="aborted", signals=dict(stop_requested=True))),
        ("one 3 s stall", dict(name="stall", hitches=((120, 3000),))),
    ]
    print(f"{'case':38}{'watcher today':48}{'prototype':17}{'strongest reasons'}")
    for label, kw in cases:
        ev, v = run(**kw)
        old = pipeline.legacy_outcome(ev)
        if old["summary"]:
            was = f"scores {old['summary']['avg_fps']:.1f} fps from {old['log']}"
        elif old["printed"]:
            was = "unscored (camera or marker)"
        else:
            was = "no figures (too few rows)"
        if len(old["stopped"]) > 1:
            was += " +stops other"
        top = [r for d, r in v["reasons"] if d == v["decision"]]
        fps = f" {v['observed_metrics']['mean_fps']:.1f}" if v["observed_metrics"] else ""
        print(f"{label:38}{was:48}{v['status'] + fps:17}{'; '.join(top[:2])}".rstrip())

    print("\n3. A tail regression that the average hides (two ABBA blocks, cap 60, B has 40 frames of about 62 ms per lap)")
    runs, old = {}, {}
    for i, name in enumerate(stats.ORDER):
        ev, v = run(name=name, seed=100 + i, **({} if name[0] == "A" else dict(tail_ms=(45,) * 40)))
        runs[name], old[name] = v["metrics"], pipeline.legacy_outcome(ev)["summary"]
    res = stats.assess(runs)
    for side in "AB":
        avg = median(old[n]["avg_fps"] for n in old if n[0] == side)
        low = median(old[n]["low1_fps"] for n in old if n[0] == side)
        print(f"  watcher, arm {side}: avg {avg:.2f} fps, '1% low' (third-slowest second) {low:.2f} fps")
    for key in ("mean_fps", "p95_ms", "p99_ms", "p999_ms"):
        t = res["table"][key]
        print(f"  {key:9} A {t['A']:.3f}  B {t['B']:.3f}  loss {t['loss_pct']:+.2f} %  "
              f"sign-flip p {t['sign_flip_p']:.3f} (smallest possible {t['min_possible_p']:.3f})")
    for key in ("h50", "h100", "h500"):
        t = res["table"][key]
        print(f"  {key:9} A {t['A']:.2f}/min  B {t['B']:.2f}/min  extra {t['extra_per_min']:+.2f}/min")
    print(f"  prototype: {res['status']} on {', '.join(res['failures'])}")

    print("\n4. A/A (same synthetic build in both arms, uncapped)")
    runs = {n: run(name=n, seed=100 + i, cap_fps=0)[1]["metrics"] for i, n in enumerate(stats.ORDER)}
    res = stats.assess(runs)
    t = res["table"]["mean_fps"]
    print(f"  {res['status']}; mean FPS effect {t['mean_effect_pct']:+.3f} %, 95 % interval "
          f"{t['ci95_pct'][0]:+.3f} to {t['ci95_pct'][1]:+.3f} %, gain shown: {t['gain_shown']}")

    print("\n5. Pairs needed to show equivalence (paired TOST, alpha 0.05, power 0.8, true difference 0)")
    print("   Arithmetic only. 'sd' is the standard deviation of paired run differences in percent.")
    margins = (1.5, 3.0, 4.0, 6.0)
    print("   sd \\ margin " + "".join(f"{m:>8}%" for m in margins))
    for sd in (0.5, 1.0, 1.5, 2.5, 4.0):
        print(f"   {sd:>10}% " + "".join(f"{str(stats.tost_pairs_needed(sd, m) or '>200'):>9}" for m in margins))
    print("   Smallest true effect a two-sided paired t test finds (power 0.8): "
          + ", ".join(f"{n} pairs {stats.detectable_effect(1.0, n):.2f} x sd" for n in (4, 8, 12, 16)))

    out.mkdir(exist_ok=True)
    kw = dict(seed=7, cap_fps=0, hitches=((95, 40), (151, 70)))
    ev, v = run(name="controlled example", signals=dict(presentation_mode_changes=None, occluded_ms=None), **kw)
    (out / "example-controlled-scoring.txt").write_text(report.text(ev, v, "Controlled scoring run A1"))
    (out / "example-controlled-scoring.manifest.json").write_text(json.dumps(report.manifest(ev, v), indent=2))
    ev, v = run(name="validation example", capture=True, capture_extra=dict(dropped_every=400), **kw)
    (out / "example-validation-with-capture.txt").write_text(
        report.text(ev, v, "Validation pass of the same run plan with independent capture"))
    ev, v = run(name="background example", mode=policy.BACKGROUND, capture=True, seed=8, cap_fps=0,
                contention=(40, 200, 1.12), hitches=((70, 55), (130, 90), (171, 60)),
                capture_extra=dict(mode_change=(118, 131)),
                signals=dict(BG, presentation_mode_changes=None, input_suppressed=412, controller_reconnects=1,
                             external_cpu_pct=31.0, external_gpu_pct=14.0, vram_budget_step_mb=512))
    (out / "example-background-exploration.txt").write_text(report.text(ev, v, "Background exploration run"))
    (out / "example-background-exploration.manifest.json").write_text(json.dumps(report.manifest(ev, v), indent=2))
    print(f"\nexamples written to {out.name}/")


if __name__ == "__main__":
    main(Path(sys.argv[1]) if len(sys.argv) > 1 else Path("examples"))
