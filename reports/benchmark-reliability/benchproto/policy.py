"""Run verdicts from aggregate state changes, for controlled scoring and background exploration.

Only counts and durations are recorded: how often focus changed, how long a cap was active,
how many polls had physical input suppressed. No key identities, text, cursor positions or
window titles are kept anywhere in this model.

A decision is one of: continue (nothing to note), annotate (kept and usable, with a note),
invalidate (kept with its reason, never scored; repeat the whole block), abort (the run was
ended early; kept with its reason).
"""
from dataclasses import dataclass, field, replace

CONTINUE, ANNOTATE, INVALIDATE, ABORT = "continue", "annotate", "invalidate", "abort"
RANK = {CONTINUE: 0, ANNOTATE: 1, INVALIDATE: 2, ABORT: 3}
CONTROLLED, BACKGROUND = "controlled", "background"

# Predeclared contention limits (ESTIMATES to calibrate on the target PC, not measurements).
# 12 % is the outside-CPU limit the earlier vicity gate uses in its Full7 suite.
EXTERNAL_CPU_LIMIT_PCT = 12.0
EXTERNAL_GPU_LIMIT_PCT = 5.0


@dataclass
class Signals:
    mode: str = CONTROLLED
    # setup
    gate_armed: bool = False
    background_cap_configured: bool = False      # JAXE_BACKGROUND_FPS in the effective settings
    diagnostics_configured: bool = False         # timing or capture switches, debug mode
    equivalence_established: bool = False        # a passed controlled-vs-background trial exists
    capture_running: bool = False                # an independent frame capture ran beside the game
    capture_cost_cleared: bool = False           # an A/A with and without capture showed no cost
    # aggregates over the scored window; None means "not observed", never "zero"
    focus_lost: int = 0
    unfocused_ms: int = 0
    background_cap_ms: int = 0
    presentation_mode_changes: int = None
    occluded_ms: int = None
    minimized_ms: int = 0
    display_changes: int = 0
    session_events: int = 0
    resize_events: int = 0
    input_reached: int = 0                       # polls where physical input reached the title
    input_suppressed: int = 0                    # polls where the gate withheld physical input
    controller_reconnects: int = 0
    viewport_valid: bool = True
    camera_mismatches: int = 0
    player_displacement_m: float = 0.0
    deaths: int = 0
    pause_or_menu_ms: int = 0
    shader_misses: int = 0
    pipelines_peak: int = 0
    dropped_draws_peak: float = 0.0
    external_cpu_pct: float = None
    external_gpu_pct: float = None
    clock_step_ms: float = 0.0
    vram_budget_step_mb: float = 0.0             # largest change of the system's budget in the window
    pacing_fallback: bool = False                # "frame latency wait did not complete" was logged
    device_lost: bool = False
    crashed: bool = False
    stop_requested: bool = False
    lease_lost: bool = False


def decide(s):
    """(decision, [(decision, reason), ...]). The strongest reason wins; all are kept."""
    why = []
    add = lambda decision, reason: why.append((decision, reason))
    scoring = s.mode == CONTROLLED
    # --- ended early ---------------------------------------------------------------------
    if s.crashed:
        add(ABORT, "the game ended by itself (a crash on B is a finding, not an outlier)")
    if s.device_lost:
        add(ABORT, "graphics device lost")
    if s.stop_requested:
        add(ABORT, "stopped by the operator")
    if s.lease_lost:
        add(ABORT, "the harness that owned the run went away")
    # --- the workload itself changed: invalid in either mode ----------------------------
    if not s.viewport_valid or s.camera_mismatches:
        add(INVALIDATE, "presented viewport left the route (camera check)")
    if s.deaths or s.player_displacement_m > 50:
        add(INVALIDATE, "player died, respawned or moved more than 50 m")
    if s.pause_or_menu_ms:
        add(INVALIDATE, "pause, map or settings menu was open")
    if s.input_reached:
        add(INVALIDATE, "physical input reached the title")
    if s.background_cap_configured:
        add(INVALIDATE, "a focus-coupled frame cap is configured (JAXE_BACKGROUND_FPS)")
    if s.background_cap_ms:
        add(INVALIDATE, "background frame cap was active")
    if s.minimized_ms:
        add(INVALIDATE, "window was minimized")
    if s.display_changes or s.resize_events:
        add(INVALIDATE, "resolution, refresh rate or window size changed")
    if s.session_events:
        add(INVALIDATE, "session locked, unlocked or changed to a remote display")
    if s.clock_step_ms > 50:
        add(INVALIDATE, "wall clock stepped against the monotonic clock")
    if s.pacing_fallback:
        add(INVALIDATE, "the presenter changed its pacing path during the run")
    if s.vram_budget_step_mb >= 256:
        add(INVALIDATE if scoring else ANNOTATE,
            "the system changed the video memory budget, which the engine's memory policy reads")
    if s.shader_misses or s.pipelines_peak:
        add(INVALIDATE, "shader or pipeline work during a warm measurement")
    if s.diagnostics_configured:
        add(INVALIDATE, "diagnostic or capture switches change the measured path")
    # --- how the picture reached the screen ---------------------------------------------
    if s.occluded_ms:
        add(INVALIDATE, "window was fully covered or presents were reported occluded")
    if s.presentation_mode_changes:
        add(INVALIDATE if scoring else ANNOTATE, "presentation mode changed during the window")
    if scoring and s.capture_running and not s.capture_cost_cleared:
        add(ANNOTATE, "independent capture ran: a validation run, kept out of the scored set")
    if scoring and s.presentation_mode_changes is None:
        add(ANNOTATE, "presentation mode not observed in this run")
    # --- focus on its own ---------------------------------------------------------------
    if s.focus_lost or s.unfocused_ms:
        if scoring and not s.equivalence_established:
            add(INVALIDATE, "focus left the game and equivalence is not established on this PC")
        else:
            add(ANNOTATE, "focus was elsewhere (count and duration recorded)")
    # --- contention: a silent mouse cannot prevent it -----------------------------------
    cpu, gpu = s.external_cpu_pct, s.external_gpu_pct
    if cpu is None or gpu is None:
        add(ANNOTATE, "outside CPU or GPU load not observed")
    loaded = (cpu or 0) > EXTERNAL_CPU_LIMIT_PCT or (gpu or 0) > EXTERNAL_GPU_LIMIT_PCT
    if loaded:
        add(INVALIDATE if scoring else ANNOTATE, "other programs took CPU or GPU time above the limit")
    # --- harmless, but written down -----------------------------------------------------
    if s.input_suppressed:
        add(ANNOTATE, "physical input was withheld from the benchmark instance")
    if s.controller_reconnects:
        add(ANNOTATE, "a controller was connected or removed")
    if s.dropped_draws_peak:
        add(ANNOTATE, "dropped draws were recorded")
    if not scoring:
        add(ANNOTATE, "background exploration: never promoted to scoring")
    decision = max((d for d, _ in why), key=RANK.get, default=CONTINUE)
    return decision, why


# ---- what an operator action produces --------------------------------------------------
# evidence: "source" = traced in BUNT at 703aff4, "docs" = documented Windows behaviour,
# "hypothesis" = plausible and unverified until a Windows trial. Signals are the deltas the
# action adds under three setups: controlled today (no gate), controlled with the gate, and
# background with the gate. Each setup starts from QUIET, which is fully observed and idle.
QUIET = dict(presentation_mode_changes=0, occluded_ms=0, external_cpu_pct=2.0, external_gpu_pct=0.0)
ACTIONS = [
    ("idle", "source", {}, {}, {}),
    ("mouse movement, no click", "source",
     dict(input_reached=40), dict(input_suppressed=40), {}),
    ("click a different window", "source",
     dict(focus_lost=1, unfocused_ms=8000), dict(focus_lost=1, unfocused_ms=8000), {}),
    ("typing", "source",
     dict(input_reached=30), dict(input_suppressed=30), {}),
    ("scrolling", "source",
     dict(input_reached=5), dict(input_suppressed=5), {}),
    ("alt-tab", "source",
     dict(focus_lost=1, unfocused_ms=8000), dict(focus_lost=1, unfocused_ms=8000),
     dict(focus_lost=1, unfocused_ms=2000)),
    ("video playback elsewhere", "hypothesis",
     dict(focus_lost=1, unfocused_ms=60000, external_gpu_pct=12.0),
     dict(focus_lost=1, unfocused_ms=60000, external_gpu_pct=12.0),
     dict(external_gpu_pct=12.0)),
    ("controller reconnect", "source",
     dict(controller_reconnects=1, input_reached=3), dict(controller_reconnects=1, input_suppressed=3),
     dict(controller_reconnects=1, input_suppressed=3)),
    ("resize or Alt+Enter", "source",
     dict(resize_events=1), dict(resize_events=1), dict(resize_events=1)),
    ("minimize", "docs",
     dict(minimized_ms=5000, focus_lost=1, unfocused_ms=5000),
     dict(minimized_ms=5000, focus_lost=1, unfocused_ms=5000), dict(minimized_ms=5000)),
    ("lock and unlock", "docs",
     dict(session_events=2, focus_lost=1, unfocused_ms=10000),
     dict(session_events=2, focus_lost=1, unfocused_ms=10000), dict(session_events=2)),
    ("remote desktop or display change", "docs",
     dict(session_events=1, display_changes=1), dict(session_events=1, display_changes=1),
     dict(session_events=1, display_changes=1)),
    ("heavy CPU or GPU work", "docs",
     dict(focus_lost=1, unfocused_ms=60000, external_cpu_pct=45.0, external_gpu_pct=30.0),
     dict(focus_lost=1, unfocused_ms=60000, external_cpu_pct=45.0, external_gpu_pct=30.0),
     dict(external_cpu_pct=45.0, external_gpu_pct=30.0)),
]


def action_table():
    """Per action and setup: what the action ADDS beyond an idle run of the same setup."""
    setups = (("controlled_today", CONTROLLED, False, 2), ("controlled_gated", CONTROLLED, True, 3),
              ("background_gated", BACKGROUND, True, 4))

    def reasons(mode, gate, delta):
        base = dict(QUIET)
        if mode == BACKGROUND:      # the game is unfocused for the whole window by design
            base.update(unfocused_ms=230_000)
        base.update(delta)
        return decide(Signals(mode=mode, gate_armed=gate, **base))[1]

    rows = []
    for entry in ACTIONS:
        row = {"action": entry[0], "evidence": entry[1]}
        for key, mode, gate, at in setups:
            idle = reasons(mode, gate, {})
            added = [x for x in reasons(mode, gate, entry[at]) if x not in idle]
            decision = max((d for d, _ in added), key=RANK.get, default=CONTINUE)
            row[key] = decision
            row[key + "_why"] = "; ".join(r for d, r in added if d == decision)
        rows.append(row)
    return rows


# ---- the run's states ------------------------------------------------------------------
RELEASE = ["release_input_gate", "release_cursor_capture", "end_owned_process", "restore_settings_and_saves"]
TRANSITIONS = {
    ("idle", "prepare"): ("prepared", ["write_manifest", "create_unique_run_directory"]),
    ("prepared", "launched"): ("booting", ["record_owned_process_identity", "arm_input_gate"]),
    ("booting", "world_reached"): ("settling", []),
    ("settling", "lap_started"): ("measuring", ["mark_window_start"]),
    ("measuring", "lap_finished"): ("closing", ["mark_window_end", "write_done_marker"]),
    ("closing", "exit_seen"): ("verifying", RELEASE),
    ("verifying", "scored"): ("scored", ["keep_evidence"]),
    ("verifying", "annotated"): ("annotated", ["keep_evidence"]),
    ("verifying", "invalid"): ("invalid", ["keep_evidence", "repeat_whole_block"]),
}
ENDED_EARLY = ("stop_requested", "crashed", "lease_lost", "timeout", "device_lost")
LIVE = ("prepared", "booting", "settling", "measuring", "closing")
TERMINAL = ("scored", "annotated", "invalid", "aborted")


def step(state, event):
    """Next state and the actions it requires. Any live state can end early, and every way
    out of a live state runs the same release list exactly once."""
    if event in ENDED_EARLY and state in LIVE:
        actions = [] if state == "prepared" else list(RELEASE)
        return "aborted", actions + ["keep_evidence", "record_reason:" + event]
    if (state, event) not in TRANSITIONS:
        raise ValueError(f"{event} is not allowed in {state}")
    nxt, actions = TRANSITIONS[(state, event)]
    return nxt, list(actions)


def walk(events):
    state, done = "idle", []
    for event in events:
        state, actions = step(state, event)
        done.extend(actions)
    return state, done
