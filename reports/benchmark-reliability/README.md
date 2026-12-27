# BUNT benchmarking: can the operator keep using the PC during a run?

Research report, 2026-12-27 (UTC), written against `main` at `703aff4`. Repository research plus an offline prototype. No benchmark was run, no setting was changed and no process was touched for it. No engine, launcher, shader or tool file is changed by this folder. Every figure produced by the prototype is synthetic and is marked so.

Three kinds of statement are kept apart throughout:

- **Observed** means read in source or documentation at a pinned revision.
- **Estimate** means a number I chose or derived by arithmetic that must be calibrated on your PC.
- **Hypothesis** means plausible, unverified, and listed again in the final section as needing a Windows trial.

---

## 1. One-page recommendation

**The question.** Can you use mouse and keyboard in another application during a long BUNT run and still get useful and honest results?

**The answer.** Useful, yes, today, for exploration. Honest enough to score, not yet. The mouse is not the reason.

1. **Mouse movement in another application does not reach a BUNT benchmark.** The mouse is read only through raw input registered without the background flag, and only while the game has captured the cursor, which requires the game to be the foreground window. Capture is dropped on focus loss. (Observed, section 2.)
2. **Focus is the signal that changes the workload, and BUNT itself is the first thing that reacts.** The launcher's default setting "Frame rate in background" is 15, and neither benchmark preset overrides it. A launcher benchmark that loses the foreground is capped at 15 frames a second by the engine, and nothing in the watcher, the CSV or the checker records that. (Observed.) This is a real contamination path, and it is triggered by a click or Alt+Tab, never by movement alone.
3. **With the cap off, three documented Windows effects still follow focus:** the CPU priority treatment of the process, the GPU scheduler's priority band, and the video memory budget, which BUNT's memory policy reads live. Whether any of them is measurable on your PC is unknown. (Documented mechanism, unmeasured effect.)
4. **A controller is the one physical input that reaches the game without focus.** Pads are read whatever window is in front, and scripted presses are added on top of the real pad, not in place of it. (Observed.)
5. **Your other work takes CPU, GPU and memory.** No input policy can prevent that. It can only be measured and written down.

So a warning on mouse movement does not show that a run was contaminated, and a silent mouse does not show that it was clean.

**Smallest safe change that lets you keep using the PC (no engine change):**

1. Turn the focus-coupled cap off for every benchmark launch. In the launcher path that is one preset entry, `BackgroundFps = 'Off'`, in `$BenchPreset` and in the new launcher's `PRESET`. In the isolated command-line path, leave `JAXE_BACKGROUND_FPS` out of the profile. Upstream's current protocol already says this for uncapped tests.
2. Have the checker refuse a scored run whose recorded settings contain `JAXE_BACKGROUND_FPS` with a value from 5 to 60.
3. Label every run `controlled` or `background` before it starts and never compare across the two labels.
4. For background runs: keep the game window fully visible on a screen you do not cover, never minimize it, and do not touch a controller.

Rollback is removing the preset entry and the checker rule. Risk: benchmark laps run uncapped in the background and draw full power while you work, which is the point.

**Larger redesign worth testing, in order:**

1. A run manifest with a unique run id, and a watcher that closes only the process it started and reads only that run's log.
2. Engine-side state counters in the CSV (foreground, video memory budget steps, display changes) so focus and its consequences are recorded, not guessed.
3. A scoped input gate at the game's input boundary, so that physical pad, keyboard and mouse input cannot reach a benchmark instance while scripted input still does.
4. An equivalence trial, controlled against background, with margins fixed in advance. Only if it passes may focus-only changes be annotated instead of invalidating a scored run.

Until step 4 passes on your PC, background runs are exploration and are never promoted to scoring.

---

## 2. What reacts when you move the mouse

### 2.1 Where each control lives

| Control | Lives in | What it does | Evidence |
|---|---|---|---|
| Detached camera and route | BUNT engine | Camera pose is a function of route distance only. It is written into the title's viewport every frame and the player is left in place. | Observed: [benchfly.rs L1-L28][b-fly-head], [camera.rs L178-L202][b-cam-hook] |
| Viewport check | BUNT engine | Every 100 ms the presented view must match a recent requested pose within 0.25 m, 2 degrees and 0.5 degrees of field of view. One mismatch invalidates the lap. | Observed: [camera.rs L58-L63][b-cam-accept], [benchfly.rs L1911-L1913][b-fly-valid] |
| Player displacement check | BUNT engine | A player move over 50 m fails a detached flight. | Observed: [benchfly.rs L1752-L1771][b-fly-drift] |
| Scripted presses | BUNT engine | Enter presses at the menus, and W/S taps only in the legacy player-warp mode. OR-ed onto pad slot 0 "whatever window has the focus". A detached lap itself needs no input at all. | Observed: [benchfly.rs L321-L348][b-fly-pad], [gameinput.rs L1339-L1346][b-in-overlay], [benchfly.rs L631-L638][b-fly-taps] |
| Keyboard read | BUNT engine | Polled with `GetAsyncKeyState`, but only while a window of the process is the foreground window. | Observed: [gameinput.rs L2421-L2457][b-in-keys] |
| Mouse read | BUNT engine | Raw input registered with `dwFlags: 0` (foreground only). Packets are used only while captured. Capture needs focus and no menu, and is released on `WM_KILLFOCUS` and `WM_ACTIVATEAPP`, which also clears the cursor clip. | Observed: [native_mouse.rs L1513-L1535][b-mouse-reg], [L705-L707][b-mouse-want], [L1841-L1857][b-mouse-unfocus], [lifecycle.rs L338-L343][b-life-kill] |
| Controller read | BUNT engine | XInput is polled with no focus test, and SDL is told to deliver pad events in the background. | Observed: [gameinput.rs L2332-L2367][b-in-xinput], [sdl.rs L90-L92][b-sdl-bg] |
| Background frame cap | BUNT engine, set by the launcher | `JAXE_BACKGROUND_FPS=<5..60>`: while another program has the focus, frames begin at most this often. | Observed: [frame.rs L190-L201][b-frame-bg], [L268-L287][b-frame-hold], called at every normal frame begin with no benchmark exemption ([L517-L519][b-frame-call]) |
| Cap default and preset gap | Launcher | Default `BackgroundFps = '15'`. `$BenchPreset` and the new launcher's `PRESET` do not list it, so a benchmark inherits the player's value. | Observed: [jaxe.ps1 L514][b-ps-defaults], [L1955][b-ps-env], [L4648-L4658][b-ps-preset], [bench.rs L28-L85][b-tauri-preset] |
| Keep-awake request | BUNT engine | The display and system keep-awake request is held only while the window is foreground, visible and not minimized. | Observed: [display_awake.rs L1-L7][b-awake] |
| Presentation stall watchdog | BUNT engine | Watches only while the game is foreground. | Observed: [stall.rs L326-L337][b-stall] |
| Throttling opt-out | BUNT engine | The process opts out of Windows execution-speed throttling and timer-resolution throttling at start. The result of the call is not checked. | Observed: [runtime.rs L274-L300][b-qos] |
| Process stop and log choice | Watcher (`bench-watch.ps1`) | Stops every `jaxe` and `jaxe-rx6000` process by name. Scores the newest `perf-*.csv` by write time. | Observed: [bench-watch.ps1 L28-L35][b-watch-kill], [L42][b-watch-csv] |
| "Don't touch" text | Launcher, Tune only | A fixed sentence in the Tune confirmation dialog. It is shown before the run and does not react to anything. | Observed: [jaxe.ps1 L798][b-ps-tune], [tune.json L7][b-tauri-tune] |
| "One machine, one owner, one timing job" | Agent guidance | Tells an agent to confirm no live session and to do offline checks if the host is busy. | Observed: [protocol.md L8][b-proto-owner] |
| "Keep the game in focus" | Upstream agent guidance, not yet in BUNT | Upstream's protocol adds this to its uncapped test rules, with `JAXE_BACKGROUND_FPS=0`. | Observed: [upstream protocol.md L3-L8][u-proto] |
| Foreground timeline `foreground.csv` | An external harness | An upstream analysis tool requires a file of `unix,active` samples. No producer exists in either repository. | Observed: [flyby_legs.py L164-L172][u-flyby], [graphics-trials.md L19][u-trials] |

### 2.2 Who produces the warning

**Observed.** Nothing in BUNT's engine, launcher, watcher or tools detects mouse movement or operator activity. A search of the tree for movement, idle-time and last-input checks finds only the fixed Tune sentence above. The upstream tree is the same.

**Hypothesis, three candidates in order of likelihood:**

1. The testing agent's own harness samples the foreground window (the `foreground.csv` that upstream's tool expects) and reports when the game is not in front. That would react to a click or Alt+Tab, and an agent could describe it as "you used the mouse".
2. The agent is applying its instructions ("one owner", "confirm no live session", upstream's "keep the game in focus") and warns on any operator activity it notices.
3. The agent platform itself detects operator input while it drives the desktop and surfaces that as a warning.

**Evidence that would identify it:** the exact warning text and whether it appears as tool output or as the agent's own sentence; the script on the PC that writes `foreground.csv`; and a search of the PC's harness scripts for `GetForegroundWindow`, `GetLastInputInfo` and `GetCursorPos`. That PC was out of scope for this research.

### 2.3 Can mouse movement still affect anything, per mode

| Path | Detached camera (default) | Legacy player-warp (`JAXE_DRIVE_CAMERA=0`) |
|---|---|---|
| Game not in front, mouse moves elsewhere | No path to the title. | No path to the title. |
| Game in front, mouse moves | Reaches the title as player camera look. The benchmark camera is overwritten every frame and checked, so the scored view does not turn. The player's own state still changes. | Reaches the title and turns the chase camera, which is the scored view. The viewport check for this mode only requires the camera to stay within 50 m of the player. |
| Game in front, click | The cursor is already captured and confined whenever the game has focus and no menu is open. Buttons reach the title. | Same. |
| Character | A stick or key can move the player. Under 50 m it is unflagged. Over 50 m the flight fails. | Player is re-warped every frame, input still fights it. |
| Interface | A physical Start or Esc can open the pause menu. F10 or the pad chord opens the settings layer. F1 toggles the performance panel. Alt+Enter changes the window. | Same. |
| Termination | Closing the window ends the title cleanly. The watcher's stop is by name. | Same. |
| Workload | Pause, map, settings layer and performance panel change what is drawn. **Hypothesis:** a pause opened by a physical button may pass today's checks, because the camera hook can keep matching while the scene is paused. | Same, plus camera direction changes what is drawn. |

Three qualifications, all observed:

- The mouse rows apply when mouse and keyboard controls are enabled. The benchmark preset does not pin the Controls setting, so this follows the player's own setting ([jaxe.ps1 L4648-L4658][b-ps-preset]).
- A cursor that merely passes over the unfocused game window still delivers ordinary mouse-move messages to its window procedure. They only drive menu hover, which is idle during a lap ([lifecycle.rs L356-L359][b-life-move]).
- Frame warp, when enabled, turns the shown picture by pending mouse movement and by the right stick ([gameinput.rs L1354-L1355][b-in-warp]). Whether a benchmark launch can have it enabled was not traced to the end and is listed as open.

---

## 3. Evidence matrix: what actually changes the measured workload

Confidence: **high** = read in source or quoted from primary documentation; **medium** = documented mechanism with unmeasured size, or a secondary reading; **low** = inference.

| # | Signal | Trigger | Effect on a BUNT lap | Source | Confidence |
|---|---|---|---|---|---|
| 1 | Engine background cap | Focus only | Frames begin at most 5 to 60 times a second while unfocused. Default 15 in launcher benchmarks. | [frame.rs][b-frame-hold], [jaxe.ps1][b-ps-defaults] | High |
| 2 | Physical controller | Any, no focus needed | Buttons and sticks reach the title beside scripted presses. | [gameinput.rs][b-in-xinput], [sdl.rs][b-sdl-bg] | High |
| 3 | Keyboard and mouse | Only while the game is in front | Reach the title. Not delivered otherwise. | [gameinput.rs][b-in-keys], [native_mouse.rs][b-mouse-reg]; Windows raw input needs `RIDEV_INPUTSINK` for background delivery ([docs][m-rawinput]) | High |
| 4 | Video memory budget | Focus, with memory pressure | Windows says the budget can "fluctuate dramatically when the user switches away to another application". BUNT's memory policy reads the live budget and logs a change of 256 MiB or more. | [Microsoft residency docs][m-residency]; [host.rs L20528-L20540][b-budget]; consumers in `cardmem.rs`, `work.rs`, `copyheaps/reserve.rs` | High for the mechanism, unmeasured |
| 5 | GPU scheduler priority band | Focus, with GPU contention | The OS re-sets scheduling properties when "an application gains or loses focus". Documented for hardware-accelerated GPU scheduling. | [driver docs][m-gpusched], [priority bands][m-bands] | Medium |
| 6 | CPU priority treatment | Focus, with CPU contention | Foreground boost returns "to its original setting when the process is no longer in the foreground". Quality-of-service is High in focus, Medium when visible, Low when minimized or fully covered. BUNT asks to be exempt from the throttled class. | [priority boosts][m-boost], [quality of service][m-qos], [runtime.rs][b-qos] | Medium |
| 7 | Timer resolution | Full occlusion or minimize | From Windows 11 a covered, minimized or otherwise invisible process is not guaranteed a higher timer resolution. BUNT opts out; the opt-out is unverified at run time. | [timeBeginPeriod][m-timer], [runtime.rs][b-qos] | Medium |
| 8 | Presentation mode | Overlap, not focus | A flip-model swap chain can leave independent flip when other content comes on top. No documentation says focus loss alone changes the mode. | [flip model docs][m-flip], [PresentMon modes][p-modes] | Medium |
| 9 | Occlusion | Covered window, lock, display off | A flip-model swap chain never receives `DXGI_STATUS_OCCLUDED` from Present, so the engine cannot learn of it there. | [DXGI status][m-status] | High |
| 10 | Session and display changes | Lock, remote desktop, mode change, hot-plug | Mode-change and session-disconnect codes; remote sessions are limited to 30 frames a second. | [DXGI status][m-status], [DXGI errors][m-error], [remote frame rate][m-rdp] | High for the codes |
| 11 | Monitor sleep | Unfocused game and an idle operator | BUNT drops its keep-awake request when unfocused. | [display_awake.rs][b-awake] | High for the code, effect is a hypothesis |
| 12 | Pacing fallback | A failed latency wait, for example across a display transition | The presenter stops using the waitable and logs it. The change is permanent for the process. | [host.rs L19644-L19656][b-latency] | High |
| 13 | Focus transition hitch | The moment focus changes | Upstream issue 549 reports a frame of 50 ms or more at 13 of 20 focus transitions and at 0 of 7 steady windows on an RX 9070 XT. | [upstream issue 549][u-549], read through a summarizing fetch | Medium |
| 14 | Driver features that react to input | Input itself | Radeon Chill regulates frame rate "based on your character and camera movements". Boost changes resolution on input. | [AMD Chill][a-chill], [AMD Boost][a-boost] | Medium, state on your PC unknown |
| 15 | Other programs' load | Real work | Takes CPU, GPU and memory from the game. | General; the earlier Vicity gate samples outside CPU and rejects above a limit ([checks.ps1][v-cpu]) | High |
| 16 | Mouse movement in another program | None | No path into the game. | Rows 3 and 8 | High |

Row 13 matters for design: even if steady background running were equivalent, the transition itself may cost a frame. Count transitions, not only unfocused time.

---

## 4. Two modes

### 4.1 Controlled scoring

Purpose: comparable native results. Fixed route and verified camera, declared cache state, true hardware settings, no capture or diagnostics, the game in front for the whole scored window, nothing else running.

Rules that go beyond today's checker:

- The recorded settings must not contain a focus-coupled cap.
- Focus leaving the game invalidates the run **until an equivalence trial has passed on this PC**. After that, a focus-only change is annotated. A cap, a presentation mode change, occlusion, a minimize, a display or session change, a wall-clock step, a pause, input that reached the title, a pacing fallback or measured outside load above the limit always invalidates.
- An invalid run stays in the record with its reason, and its whole ABBA block is repeated under matched conditions, as the protocol already requires. A crash or hang on B is a finding.
- A state that was not observed is written as "not observed". It is never read as zero.
- Independent capture runs are validation runs. They check the engine's meter and the presentation mode, and they stay out of the scored set until an A/A with and without capture shows that capture costs less than the noise limit.

### 4.2 Background exploration

Purpose: let you work while laps run, and get figures that are honest about what they are.

- Cap off, window visible and not covered, game not in front, input gate armed when it exists.
- Focus elsewhere is expected and recorded as a duration and a count of transitions.
- A presentation mode change, outside load, a video memory budget step, a controller connect or withheld input is an annotation.
- A cap that engaged, a minimize, full occlusion, a display or session change, a pause, or input that reached the title invalidates the run.
- Every background run carries `promotable_to_scoring: false`. The manifest check refuses anything else.

What the input gate must and must not do is fixed by your constraints. It acts only inside the benchmark process, at the point where host input becomes the title's input. It withholds physical pad, keyboard and mouse input from that instance, keeps scripted input, never confines the cursor, and ends on completion, crash, cancel, a lost lease, the stop chord or the window's close. It installs no hook, injects nothing, forces no focus, locks nothing, hides no warning and stores no key identity. The Rust model in `input-gate/` encodes exactly this and its tests check each clause.

One earlier design choice should **not** be carried over. The Vicity gate puts the previously focused window back in front with `AttachThreadInput` and `SetForegroundWindow` ([gate.ps1 L1786-L1806][v-fg]). That is forcing focus. The equivalent result without it is to start the game's window without activating it.

### 4.3 State diagram

```mermaid
stateDiagram-v2
    [*] --> Prepared: write manifest, unique run directory
    Prepared --> Booting: process started, identity recorded, input gate armed
    Booting --> Settling: world reached (scripted Enter presses only)
    Settling --> Measuring: lap started, window opens
    Measuring --> Closing: lap finished, done marker written
    Closing --> Verifying: owned process exit seen, gate and cursor released, settings and saves restored
    Verifying --> Scored: controlled, nothing above an annotation
    Verifying --> Annotated: background, nothing above an annotation
    Verifying --> Invalid: any invalidating reason, repeat the whole block
    Prepared --> Aborted: stop or timeout
    Booting --> Aborted: stop, crash, lost lease, timeout, device lost
    Settling --> Aborted: same
    Measuring --> Aborted: same
    Closing --> Aborted: same
    Aborted --> [*]: evidence and reason kept
    Scored --> [*]
    Annotated --> [*]
    Invalid --> [*]
```

Every way out of a live state runs the same release list exactly once: release the input gate, release any cursor capture, end the owned process only, restore settings and saves. The prototype tests this for every state and every early-exit event.

### 4.4 What the operator can do

Decisions are what the action **adds** to an otherwise idle run of that setup. They are generated by the prototype's policy from the signals each action produces, so this table and the code agree. "Today" means BUNT at `703aff4` with the cap already off. With the cap on, every focus change is invalid in both modes.

| Action | What reacts | Controlled, today | Controlled, with gate | Background, with gate | Basis |
|---|---|---|---|---|---|
| Idle | Nothing | Continue | Continue | Continue | Source |
| Mouse movement, no click | In front: mouse look reaches the title. Elsewhere: nothing. | Invalidate | Annotate | Continue | Source |
| Click a different window | Focus leaves. Capture released. | Invalidate | Invalidate | Continue | Source |
| Typing | In front: keys reach the title and the layer's own keys act. Elsewhere: nothing. | Invalidate | Annotate | Continue | Source |
| Scrolling | In front and captured: wheel reaches the title. Elsewhere: nothing. | Invalidate | Annotate | Continue | Source |
| Alt+Tab | Focus leaves and returns. A transition may hitch. | Invalidate | Invalidate | Continue, transitions counted | Source, hitch is medium |
| Video playback elsewhere | GPU and memory load. Plane and composition effects unknown. | Invalidate | Invalidate | Annotate | Hypothesis |
| Controller reconnect | Pad input reaches the title with or without focus. Device change is masked in a benchmark. | Invalidate | Annotate | Annotate | Source |
| Resize or Alt+Enter | Swap chain and viewport change. | Invalidate | Invalidate | Invalidate | Source |
| Minimize | No presentation, lowest priority class. | Invalidate | Invalidate | Invalidate | Documentation |
| Lock and unlock | Session switch. | Invalidate | Invalidate | Invalidate | Documentation |
| Remote desktop or display change | Mode change, possible device removal, 30 fps limit. | Invalidate, abort on device loss | Same | Same | Documentation |
| Heavy CPU or GPU work | Contention. | Invalidate | Invalidate | Annotate with measured load | Documentation |

Abort is reserved for runs that end early: operator stop, crash, device lost, lost lease, timeout. Only aggregate state changes are recorded: counts and durations.

---

## 5. Accuracy and versatility

### 5.1 What the engine records today

**Observed.** One interval per rendered frame: the time between two consecutive passes through the present path, on the monotonic clock ([host.rs L18753-L18762][b-meter]). One CSV row a second carries every interval of that second in `present_us`, plus wall-clock `unix_ms` and a monotonic `seconds` column ([perflog.rs L1-L20][b-perf-head], [L129-L135][b-perf-cols]). The file is `logs\perf-<local time to the second>.csv` under the working folder, created by truncation, with no run or process in its name ([L281-L318][b-perf-open]).

Three places compute "lows" from this file in three ways:

| Place | Rule | Source |
|---|---|---|
| Row percentiles inside the CSV | index `round((n-1)*q)` within one second | [perflog.rs L187-L193][b-perf-rank] |
| Merge checker | nearest rank, index `ceil(q*n)-1`, over the raw intervals of the lap | [compare.py L129-L140][b-cmp-metrics] |
| Watcher and new launcher | mean of the per-second `fps` column, and "1% low" as the per-second value at sorted index `floor(0.01*rows)` | [bench-watch.ps1 L61-L71][b-watch-score], [score.rs L199-L207][b-tauri-csv] |

The third rule is a tail inferred from one-second averages. For a 235 second lap its "1% low" is the third-slowest second. It also feeds a persisted decision: the CPU balance trial keeps a setting from one balanced run followed by one original run, in fixed order, when the mean is 2 % higher and that "low" is not lower ([bench-watch.ps1 L7-L26][b-watch-cpu]).

**Gaps.** No per-frame absolute time and no performance-counter value, so a join to an outside capture rests on wall clock. No foreground, occlusion, display or presentation state. No frame type. The `dropped` column counts dropped draws, not frames. A Present result other than success is logged once per distinct code and never counted ([host.rs L20435-L20462][b-present-result]). The run log does carry a coarse foreground flag with each hardware sample ([threads.rs L135-L141][b-hw-fg]) and mouse capture transitions with `window_focused`, which are usable evidence today.

### 5.2 Exact definitions

For the `n` intervals `t_i` (microseconds) that lie wholly inside the scored window, with `T` their sum:

| Figure | Definition |
|---|---|
| Mean FPS | `n * 1e6 / T`. Never the mean of per-second or per-frame rates. |
| p50, p95, p99, p99.9 | Nearest rank on the sorted intervals: index `ceil(q*n) - 1` (Hyndman and Fan type 1). The rule is written out because tools disagree: CapFrameX interpolates (R-8) on per-frame FPS, OCAT interpolates linearly, Vicity uses `floor(n*q)`. |
| Tail support | Samples at or beyond the quantile: `n - ceil(q*n) + 1`. Below 10 the figure is printed as sparse and not used for a verdict. (Estimate.) One lap at 60 fps gives about 14 samples beyond p99.9. The 600 to 1,200 m section at 20 m/s gives about 19 beyond p99 and 2 beyond p99.9. |
| p99 FPS and p99.9 FPS | `1000 / p99_ms`. A percentile low. |
| 1 % low and 0.1 % low, worst-frames average | `k * 1e6 / (sum of the slowest k intervals)` with `k = ceil(0.01*n)` or `ceil(0.001*n)`. |
| Time over a budget `b` of 16.67, 11.11 or 8.33 ms | Frames with `t_i > b + 0.25 ms`; their summed time; their lateness `sum(t_i - b)`; the share of `T`. The 0.25 ms tolerance (estimate) is needed because under a cap at the budget's own rate, pacing jitter otherwise reads as about half of all frames. The prototype hit exactly this: a perfectly paced 60 fps run read 100 % over 16.67 ms without it. |
| Hitches | Counts and per-minute rates of intervals of 50, 100 and 500 ms or more, as in the protocol. |
| Lost events | Rows whose intervals do not add up to their time span within 125 ms (existing rule), and presents an independent capture saw that the log lacks. |

A printed figure never says just "1 % low". It names which of the two it is. The watcher's per-second figure is a third thing and is retired from any decision.

Handling rules:

- **Empty bins.** A second with no row is a stall. Its whole length is one interval in the next row. It is never missing data and never dropped. The prototype shows the watcher's average charging a 3 second stall as one slow second (0.3 % loss) where frames over time gives 1.3 %.
- **Truncation.** Partial rows at the window edges are excluded from the score and inspected separately. A run needs a full row after lap end. An interval is capped at 2^32 - 1 microseconds.
- **Timestamp drift.** Keep the per-row 125 ms rule. Add a step check between `unix_ms` and the monotonic `seconds` column (over 50 ms invalidates, estimate), because lap markers are wall-clock times and a clock correction moves the window.
- **Rendered and generated frames.** The engine meter counts one interval per rendered frame whether or not frames are generated. Generated frames exist only in an outside capture, through its `FrameType` column, and are reported apart.
- **Dropped frames.** Rendered frames that never reached the screen are visible only in a capture (`MsBetweenDisplayChange` and `MsUntilDisplayed` read `NA`). They are counted beside the displayed cadence and never folded into the present cadence.
- **Multiple swap chains.** Capture state is per process and swap-chain address. Use the chain with the most rendered presents. If the others carry more than 30 % of presents (estimate), no single chain carries the picture and validation fails.
- **Processor, graphics card, presentation, display.** The engine's per-second `preparing_ms`, `gpu_wait_ms` and card-clock columns are averages and serve attribution only. A per-frame split comes from capture columns and is always labelled with its source.

### 5.3 Validation against PresentMon

Source-verified facts at PresentMon `02aa0982` (2.7.0 in development; highest tag v2.6.1):

- The default CSV has `TimeInMs`, `MsBetweenPresents`, `MsBetweenDisplayChange`, `MsUntilDisplayed`, `MsInPresentAPI`, `MsCPUBusy`, `MsCPUWait`, `MsGPUBusy`, `MsGPUWait`, `PresentMode`, `AllowsTearing`, `ProcessID`, `SwapChainAddress` and, with `--track_frame_type`, `FrameType` ([CsvOutput.cpp L534-L679][p-cols]). Two older layouts exist behind `--v2_metrics` and `--v1_metrics`.
- `FrameType` needs application or driver instrumentation. The strings are `Application`, `Intel XeSS-FG`, `AMD AFMF`, `AMD FSR-FG`, `Unknown` ([L25-L80][p-strings]). v2.6.1 has no FSR case and prints `Unknown`. Without instrumentation every present reads as rendered, so frame generation must also be off by configuration.
- There is no focus or foreground column. A composition change shows in `PresentMode` and `AllowsTearing`. Presents that return occluded are discarded and produce no row ([TraceConsumer L2919-L2940][p-occluded]).
- Input latency columns are filled only when the target process retrieved an input message since its last present ([L1859-L1900][p-input]). That makes them an outside sign that input reached the game.
- Lost ETW buffers and events are reported as warnings at exit ([MainThread.cpp L448-L459][p-lost]). It needs administrator rights or the Performance Log Users group. Its consumer thread runs at time-critical priority. The repository documents no overhead figure.

Recipe:

1. Validation laps are separate from scored laps and run the same plan.
2. Capture only the owned process by id, with frame type, display metadata and raw performance-counter time enabled. Check the flag names against `--help` of the installed build.
3. Compare over the wall-clock span of the scored rows: rendered presents on the main swap chain against engine intervals, within one frame at each edge; summed engine time against the span, within 1,000 parts per million (estimate).
4. Report presentation modes seen, displayed cadence and rendered frames never shown, apart from the engine's figures.
5. A capture with lost events, a count mismatch or no rows for the owned process fails validation and says which.

The prototype aligns by time. My first version aligned by matching the interval pattern and failed on its own clean case: under a frame cap every interval is the same and the match is ambiguous. That is why the plan adds a performance-counter value and frequency to lap markers and rows.

### 5.4 Route, sections, traversal, caches and presets

**Observed.** The loop is 4,698.6 m ([benchfly.rs L62-L72][b-route]). In fixed-time traversal distance is speed times real time since the first route callback. In fixed-step traversal it is the step times the frame index ([L1696-L1699][b-fly-pace]). The checker refuses fixed-step runs ([compare.py L398-L415][b-cmp-block]) and trims a fixed 5 seconds after lap start ([protocol.md L47][b-proto-score]).

Proposals:

- **Sections are declared in metres.** City section 600 to 1,200 m, full route from 100 m. A 100 m lead-in replaces the 5 second trim, because 5 seconds is 100 m at 20 m/s and 250 m at 50 m/s. At 20 m/s the city section is seconds 30 to 60 of the lap; at 50 m/s it is seconds 12 to 24.
- **The quieter control** is chosen from data, not by eye: the 600 m stretch with the lowest median draws per frame in three warm A laps, fixed in the experiment note before B is measured. I did not pick one because the route's load profile is not in the repository.
- **Verify the place, not the clock.** Compare recorded distance in the progress file against speed times elapsed, and require the viewport check for the same window.
- **20 and 50 m/s are separate comparisons**, as the protocol says. So are cold and warm, each resolution and ray-tracing preset, and each PC.
- **Fixed time is the scored traversal.** Fixed step (one third of a metre a frame equals 20 m/s at 60 fps) is a diagnostic: frame `k` shows the same place in A and B, which makes per-frame work comparable, but lap duration then depends on frame rate. It stays out of timing verdicts.
- **Short smoke test.** One lap at 50 m/s (94 seconds), unscored, checking only validity: world reached, viewport pass, done marker, log covers the lap, no shader work, no dropped draws.
- **Stability test.** Three or more laps with the existing memory soak tool, and pooled p99.9 clearly labelled as pooled.
- **Workload sameness.** Median draws per frame per section must agree between arms within a predeclared band (10 % in Ctavi's method), which catches changed rendering quality that timing alone hides. Add recorded resolution, upscaler, exposure and detail settings to the settings hash.
- **Already detected and kept:** shader misses and pipelines in the making during a warm lap, dropped draws, video memory over budget. **Device loss** is read from the run log and aborts.

**Hypothesis.** Traffic and crowd are simulated by the title and may differ run to run. "Repeatable seeds" today covers the save copy and the cache state, not the title's random numbers. The A/A set measures how much that matters.

### 5.5 Effect sizes, noise and repetitions

**Predeclared, to be fixed in the experiment note before B is looked at:**

| Item | Value | Status |
|---|---|---|
| Regression limits | FPS loss over 3 %, p95 over 8 %, p99 over 12 %, p99.9 over 15 %, extra 50 ms hitches over 3 a minute, extra 100 ms hitches over 0.5 a minute, any extra 500 ms freeze | Existing protocol. Its cited source now returns HTTP 451, so these are no longer verifiable upstream and rest on your own calibration. |
| Smallest gain worth claiming | Per experiment; no smaller than the baseline range of the A runs | Existing rule |
| Noise limit | Standard deviation of paired A/A run differences. Planning value: 0.2 to 1.3 % for FPS and 0.7 to 2.5 % for p99 | Estimate, derived from the four-launch ranges the Vicity gate README reports on one RX 9070 XT. Different build and PC. Replace with your own A/A. |
| Equivalence margins, controlled against background | FPS within 1.5 %, p95 within 4 %, p99 within 6 %, p99.9 within 7.5 %, 50 ms hitch rate within 1.5 a minute | Estimate: half of each regression limit |
| Error rates | One-sided 5 % per test, 80 % power | Convention |

**What two ABBA blocks can and cannot show.** Two blocks give four pairs. An exact paired sign-flip test on four pairs cannot produce a two-sided p-value below 0.125, so two blocks can never support "significant at 5 %". They remain the right baseline for screening against fixed limits, which is how the protocol already uses them: both blocks must agree in direction and the gain must exceed the larger of the planned minimum and the baseline range. Keep that. Add, per metric, the four paired effects as `100 * ln(B/A)`, their mean, the Hodges-Lehmann estimate and a 95 % interval, and print the smallest reachable p-value next to any p-value so nobody over-reads it.

**When to add blocks.** A claimed gain that passes the two-block rule and matters gets two more blocks. Eight pairs can reach p = 0.008 and find a true effect of about 1.15 standard deviations of the paired differences with 80 % power; four pairs need about 2.1. The decision to extend is made by rule before looking, never because a result was disappointing.

**Run-level only.** Frames inside one run are correlated, so an interval built from frames is far too narrow. Each run is reduced to its figures first. Pooled per-arm tails may be shown for information and are labelled pooled.

**A/A test.** Two blocks with the same build in both arms, same everything. It must come out with no gain shown and no regression. Its paired differences give the noise limit and feed the sample-size table. Run it once per condition before the first real comparison and again after a driver or Windows update.

**Equivalence test for background use.** Pairs of one controlled and one background lap in ABBA order, same build. Two one-sided tests against the margins above. Pairs needed for 80 % power when the true difference is zero (arithmetic, from the prototype):

| Standard deviation of paired differences | Margin 1.5 % | 3 % | 4 % | 6 % |
|---|---|---|---|---|
| 0.5 % | 3 | 3 | 2 | 2 |
| 1.0 % | 6 | 3 | 3 | 3 |
| 1.5 % | 11 | 4 | 4 | 3 |
| 2.5 % | 26 | 8 | 6 | 4 |
| 4.0 % | 63 | 17 | 11 | 6 |

Plan for twelve pairs (six blocks of controlled, background, background, controlled) and fix that number before starting. A wide interval means "not shown equivalent". It does not mean "different", and it does not allow promotion. Equivalence is shown per kind of operator activity, in this order: focus elsewhere with an idle operator, light typing and browsing, then video playback. Passing one does not cover the next.

**No favourable retries.** Every attempt is kept with its reason. A block is repeated only for a recorded external cause, and the repeat replaces nothing.

**Capture overhead.** Scored runs carry no capture. Capture becomes allowed in scored runs only after an equivalence test of capture on against capture off passes with the same margins.

---

## 6. The two hazards, rechecked

**Observed at `703aff4`, unchanged, and identical upstream at `6fa3d3b`:**

- The watcher stops all processes named `jaxe` or `jaxe-rx6000` ([bench-watch.ps1 L35][b-watch-kill]). It gives up waiting when no such process exists after the first minute, so another running session also keeps it waiting ([L30-L33][b-watch-kill]).
- It scores the newest `perf-*.csv` under the install's `logs` by write time ([L42][b-watch-csv]). The lap's time window is its only protection: a foreign log usually has rows in the same window if another session is running.
- The done file is written on every exit path with the reason as its text ([benchfly.rs L282-L295][b-fly-done]). Its existence means "ended". The watcher checks the text only for detached flights ([bench-watch.ps1 L49-L53][b-watch-detached]).
- The launcher isolates each benchmark's data in a fresh GUID folder and names the run folder to the second ([jaxe.ps1 L2259-L2283][b-ps-bench]).
- The new launcher in `launcher/` already owns its child by handle inside a kill-on-close job, asks the window to close, waits 25 seconds and then ends only that process and what it started ([game.rs L78-L141][b-tauri-game], [held.rs L1-L5][b-tauri-job]). Its comment says other installs' games are not touched, "unlike with `bench-watch.ps1`". It still picks the newest CSV with no time filter ([score.rs L199-L207][b-tauri-csv]).
- The isolated command-line layout in the protocol already puts the CSV inside the run's own folder, because the engine writes to `logs` under its working directory, and tells the agent to end only its own process ([protocol.md L17][b-proto-cli]).

**Which harness the testing agent uses is not knowable from the repository.** Three exist. What would tell: a `result.txt` beside `tp-log.txt` and a hidden PowerShell child means the watcher; a `profile.txt` in the run folder means the command-line layout; a `benchmark` fact in the new launcher's state means the new launcher.

**Design (all of it in the prototype's `ownership.py`, tested):**

| Concern | Rule |
|---|---|
| Run identity | A run id made by the harness before launch, a run directory named by it, the manifest written first. The engine echoes the id into the route log, the done marker and the CSV header (new, small). |
| Process ownership | Keep the handle from process creation. Identity is process id plus creation time. Put the process in a kill-on-close job so relaunches and children are covered. |
| Stop | Ask the owned process's window to close, wait a bounded time, then end that handle or job. Never by name. |
| Process id reuse | If the id now has another creation time, skip and report. Never end it. |
| Unrelated sessions | Never a target. A controlled run refuses to start while another engine process exists, because it is contention. It does not close it. |
| Completion | Done text equals the success text, carries this run id, is newer than the run, the route log has a finished lap, the owned process's exit was seen, and a full CSV row follows lap end. |
| Log selection | Only this run's own `logs`, first row not older than the process, exactly one file covering the lap. Otherwise the run is invalid with the reason. |
| Stale data | Stale marker, stale log and foreign id are each named reasons. |
| Cleanup and restore | Same list on every exit path. Per-run data folders are removed only by the harness that made them, by exact path, after the evidence is hashed. |
| Untrusted text | Logs and paths are parsed with fixed patterns and size limits, never executed, and redacted before they leave the PC, as the launcher's report path already does. |

---

## 7. The prototype

Location: this folder. `PROTOTYPE.md` lists the parts. Python standard library only, plus a dependency-free Rust crate. `TESTLOG.txt` holds the full output: 45 Python tests and 9 Rust tests pass.

Scenarios covered, each as a named test on deterministic synthetic evidence: clean input; harmless mouse movement; actual camera drift; missing frames, with and without capture; wrong process; stale data; process id reuse; false completion; focus change with and without throttling; competing GPU work; aborted run; a regression hidden by average FPS; a long stall; A/A; ABBA drift cancellation; equivalence passing and failing; capture with generated, dropped and second-swap-chain presents; manifest validity.

**Which existing decisions it would change** (same synthetic evidence given to a reproduction of the watcher's rules):

| Case | Watcher at `703aff4` | Prototype |
|---|---|---|
| Mouse moved elsewhere, background run, input withheld | Scores it; an agent warning would discard it | Kept and annotated; figures identical to the untouched run |
| Mouse input reached the title, controlled | Scores it | Invalid |
| Second session running, its log is newer | Scores the other game's log (44 fps instead of 60 in the synthetic case) and stops the other session | Scores its own log, leaves the other session alone |
| 40 frames missing from the log | Scores it | Invalid: row intervals do not add up |
| 5 frames missing | Scores it | Scored without capture (inside the 125 ms allowance), invalid with capture |
| Focus left, no cap | Scores it | Invalid for scoring until equivalence is shown; figures unchanged; annotated in background mode |
| Focus left, 15 fps cap engaged | Scores 54 fps and blames the build | Invalid in both modes |
| Other program used the GPU | Scores it | Invalid for scoring, annotated with the measured load for exploration |
| One 3 second stall | 0.3 % loss in the average | 1.3 % loss, one freeze counted |
| Tail regression at equal average (40 frames of about 62 ms a lap) | Average falls 0.8 %; no rule fires | Regression on p99.9 (+270 %) and 50 ms hitches (+10 a minute). FPS loss 0.8 % and p99 unchanged, so neither alone would show it. |
| Done file written by a stop, legacy route | Ends the wait and may score | Invalid |
| CPU balance trial | One pair, fixed order, per-second low, persisted | Would need an ABBA block and raw-interval figures before persisting |

The repository's merge checker already catches the tail regression; the watcher and the new launcher's scorer do not. The prototype adds to the checker the ownership, focus, cap, capture and naming rules, not the limits.

---

## 8. Minimal run manifest

`run-manifest.schema.json` in this folder (JSON Schema 2020-12), with a dependency-free check in `benchproto/manifest.py`. Required blocks:

| Block | Fields |
|---|---|
| Identity | `schema`, `run_id`, `mode` (controlled or background), `created_utc` |
| `experiment` | id, arm, block, position in ABBA order, cold or warm, hash of the predeclared note |
| `build` | full commit, patch hash, engine SHA-256, features |
| `settings` | hash of effective settings, resolution, refresh rate, frame cap, VSync, frame generation, ray tracing, `background_cap` (only `off` is valid), window mode |
| `route` | hash, fixed time or fixed step, speed, step, laps, sections in metres |
| `ownership` | process id, creation time, job used, how it closed, others untouched |
| `window` | lap start and end, scored metres, frames, seconds |
| `evidence` | SHA-256 of each unedited file |
| `signals` | the aggregate counts and durations of section 4; `null` means not observed |
| `verdict` | status, decision, reasons, `promotable_to_scoring`, figures |

It holds no user name, absolute path, window title, key identity or cursor position. Two cross-field rules: a background run can never be promotable, and a run that is not scored must list its reasons. The two example manifests in `examples/` validate.

---

## 9. Implementation plan

Each step is one change with its own check and rollback. Steps 1 and 2 are the "smallest safe change".

| # | Change | Where | Check before calling it done | Risk | Rollback |
|---|---|---|---|---|---|
| 1 | Benchmark presets set the background cap off | `$BenchPreset` in `release/jaxe.ps1`, `PRESET` in `launcher/src-tauri/src/tune/bench.rs` | Launcher fixture: emitted environment has no `JAXE_BACKGROUND_FPS` for a benchmark and still has it for Play; nearby control: Pause and Loading caps unchanged | Laps run at full rate while unfocused; none for foreground runs | Remove the entry |
| 2 | Checker refuses a scored run with a focus-coupled cap, and prints mode | `compare.py` blockers and tests | A fixture profile with `JAXE_BACKGROUND_FPS=15` is INVALID; one with `0` or without passes | Old captures with the default cap become invalid, which is correct but noisy | Revert the rule |
| 3 | Protocol text: modes, operating rules, unnamed "1 % low" retired | `protocol.md`, picking up upstream's uncapped section | Read-through against the commands | None | Revert |
| 4 | Watcher owns its process and its log | `bench-watch.ps1` gets the process id and start time; stop by id with a start-time match; CSV filtered to this run | Fixture with a second fake engine process and a newer foreign CSV: the other survives and is not scored | Launcher must pass the id; a relaunched engine needs the job or a family walk | Keep the old parameter path behind a switch for one release |
| 5 | Run manifest and validator | New tool beside `compare.py`, schema in the skill | Example manifests validate; malformed ones fail with the field named | Schema churn | Version field |
| 6 | Engine state in the CSV | Appended columns: foreground samples and transitions per second, display-change count, non-success presents, performance-counter value; run id echoed into route log, done marker and CSV | Unit tests on the row writer; checker still accepts old files because columns are additive | A changed measured path. Needs a matched A/A before and after. | Columns behind the existing `bench` feature; revert |
| 7 | Scoped input gate | `JAXE_BENCH_INPUT_GATE=1`, default off; a source wrapper under the script wrapper, and the mouse capture policy | The Rust model's tests ported; on Windows: pad, keys and mouse withheld, scripted Enter still passes, cursor free, stop chord and window close work, normal input back after every exit | A stuck gate would leave a benchmark instance deaf. The lease and the benchmark-only arm rule bound that. | Unset the switch |
| 8 | A/A set, then the equivalence trial | Windows PC, by the timing owner | Section 10 | Time on the PC | None needed |
| 9 | Policy update | Only if step 8 passes: focus-only becomes an annotation in controlled scoring | Checker fixtures for both states | Over-trusting one PC's result | Flip the flag back |

Steps 4 to 7 touch code other agents may be working near. None of them touches rendering, lighting or frame attribution.

---

## 10. Windows validation checklist

For the timing owner on the PC, when the current runs are finished. Nothing here was done.

**Setup, once**
- [ ] Record Windows build, driver, power plan, hardware-accelerated GPU scheduling state, Game Mode state, monitors with resolution and refresh rate, and whether Radeon Chill, Boost, Anti-Lag or fluid motion frames are on for the engine executable.
- [ ] Confirm the effective launch environment has no `JAXE_BACKGROUND_FPS`, and note the Pause and Loading caps.
- [ ] Identify the warning's producer: the exact text, where it is printed, and the script that samples the foreground.
- [ ] Identify which harness the agent uses (section 6).

**Does anything reach the game? (short laps, unscored)**
- [ ] Game unfocused on monitor 2, move the mouse on monitor 1 for the whole lap. Expect: no `native mouse capture` lines, viewport pass, figures inside A/A noise.
- [ ] Same, typing in another program.
- [ ] Same, pass the cursor across the game window without clicking.
- [ ] Controller: press Start, move a stick, unplug and replug, with the game unfocused. Record what the title did and whether today's checks flagged it.
- [ ] Game focused: open pause with a physical button during a detached lap. Does the viewport check still pass? Does draws per frame change?

**Does focus alone change anything? (capture on, validation laps)**
- [ ] `PresentMode` before, during and after a click into another window that does not overlap the game.
- [ ] Same with a partly overlapping window, a fully covering window, the task switcher, and a video playing on the other monitor.
- [ ] `vram_budget_mb` in the CSV across each focus change, per ray-tracing preset, and any "changed its budget" line in the log.
- [ ] Frame time at each focus transition: is there a frame of 50 ms or more?
- [ ] Process power-throttling state and measured timer period while focused, unfocused, covered and minimized.
- [ ] Hardware-accelerated GPU scheduling on and off, with an idle focused program and with a GPU-using focused program.

**Session and display**
- [ ] Win+L and unlock, monitor sleep with an idle operator, remote desktop attach and detach, refresh-rate change, monitor unplug. Record device removal, the "frame latency wait did not complete" line, and present rate.

**Meter validation**
- [ ] Engine intervals against PresentMon for one full lap capped and one uncapped: counts within one frame per edge, summed time within 1,000 ppm, zero lost events.
- [ ] Capture cost: A/A with and without capture.

**Noise and equivalence**
- [ ] A/A: two ABBA blocks, same build, controlled. Record the paired standard deviations and re-read the sample-size table.
- [ ] Equivalence, idle operator: twelve pairs, margins and count fixed beforehand.
- [ ] Equivalence, light office work. Then video playback. Each separately.
- [ ] Input gate, when built: every clause of step 7.

---

## 11. Example reports

Three files in `examples/`, each headed "SYNTHETIC - generated offline, not a measurement":

- `example-controlled-scoring.txt` with its manifest: a scored run, one annotation ("presentation mode not observed in this run").
- `example-background-exploration.txt` with its manifest: an annotated run with focus elsewhere for the whole window, 412 polls of withheld input, a presentation mode change seen by capture, a video memory budget step, outside load of 31 % CPU and 14 % GPU, and the line "never promoted to scoring".
- `example-validation-with-capture.txt`: the controlled plan with capture, showing the meter cross-check and displayed cadence kept apart.

---

## 12. Earlier and neighbouring work

**Vicity.** The repository is `saka-at/vicity`, head `9f67fe2` (2026-12-20). BUNT's own source names it as the origin of parts of the new launcher, including the job object that owns a benchmark's game ([held.rs L1-L5][b-tauri-job]). What it already has:

| Idea | In Vicity | Carry over? |
|---|---|---|
| A background mode by default: "By default a run leaves the PC to its user", with the caveat "Work on the PC takes CPU and GPU time from the game: for numbers to compare, leave the PC alone or expect more noise" | [gate README L807-L821][v-readme] | Yes. This is the closest prior art for your question. |
| Mode recorded as `gate.window`, and the README says compare refuses to mix the two | [gate.ps1 L2599-L2600][v-window]; the refusal itself was not located in code | Yes, and enforce it in the checker |
| Controls pinned to controller only for benchmark runs, with the warning "A controller that is switched on still reaches the game: leave it alone" | [bench.rs L58-L66][v-pinned], [gate README L807-L821][v-readme] | Yes as a stopgap; the input gate closes the controller hole |
| Physical pad input recorded apart from scripted input; a run is `touched` if it falls inside a measured segment | [record.rs L1-L22][v-record] | Yes: it is the right evidence for "input reached the title" |
| Job object, handle-based stop, refusal to start beside another engine | already ported into BUNT's new launcher | Done |
| Outside-CPU sampling with a sustained limit | [checks.ps1 L109-L122][v-cpu] | Yes, and add GPU |
| Paired comparison with at least three pairs, both average and p99 must agree, "Never rerun it to get an admitted comparison" | [compare.rs L722-L790][v-ttest], [gate README L1103][v-norerun] | Yes for the no-rerun rule |
| Putting the user's window back in front by attaching thread input | [gate.ps1 L1786-L1806][v-fg] | No. It forces focus. |
| Gaps there: log chosen by newest write time with a "since" filter only; foreground label asserted, not observed; no equivalence test; no outside capture | review of the files above | Addressed in this design |

**Upstream Jaxe** at `6fa3d3b` (2026-12-27) is 61 commits past the merge base `a11a5ef`. The benchmark, input-overlay, CSV and checker files are identical to BUNT. Upstream's protocol has gained an uncapped-test section that sets `JAXE_BACKGROUND_FPS=0` and says "Keep the game in focus", and a tool that expects a `foreground.csv`. BUNT has neither yet.

**Other ports and emulators.**

| Project | Idea that transfers | Source |
|---|---|---|
| QFV | Mouse look and custom bindings are disabled inside the process while a route drives; a steady-state start rule; ABBA by lap inside one run; a lock that refuses GPU tests outside a queue | [gameinput.rs L770-L778][q-gate], [bench.rs L1-L30][q-bench] |
| Dolphin, RPCS3 | The focus gate sits at the emulated-controller boundary inside the process, not in the operating system | [Dolphin Core.cpp L1034-L1044][d-gate], [RPCS3 cellPad.cpp L353-L358][r-gate] |
| Ctavi | Same window state in both arms; a gap check on the per-frame log; draws-per-frame sameness | [ab-testing.md][c-ab] |
| Revive | Its "1 % low" is the mean of the slowest 1 % of frame times: a third definition in the family | [BENCHMARKING.md][rv-bench] |
| Strata | Validate inputs against a closed schema before comparing | [bench-check.py][s-check] |
| CapFrameX | Three named kinds of low; run outliers flagged by deviation from the median. Its "replace until clean" mode is the retry pattern to avoid. | [FrametimeStatisticProvider.cs L250-L421][cx-stats], [OverlayService.cs L587-L687][cx-agg] |
| OCAT | Last commit 2023-09-20. Linear-interpolated percentiles. Its capture target is the foreground window's process, a reminder that tools assume focus. | [Recording.cpp L726-L739][o-pct], [L482-L536][o-fg] |

What transfers to Direct3D 12 on AMD: everything about ownership, identity, formulas, statistics and the input boundary, since none of it depends on the graphics interface. What does not transfer without a trial: every statement about presentation modes, overlay planes, driver scheduling and frame-type labelling, which are driver and hardware specific. CapFrameX's own notes report display columns reading `NA` for about 30 % of frames with FSR frame generation on an RX 9070 XT under one PresentMon version ([note][cx-amd]), so displayed-cadence figures on your card need their own check.

**Gaps I could not close.**

- `activity.wtf` and `git.gtahub.st` (Larp More Better) were not reachable during this research. Their methods and tracker versions are unverified. In BUNT, `activity::result` writes a local `runs.txt` only; no upload to that host exists in the tree.
- `skuza-oss/vodka`, the cited source of the regression limits, returns HTTP 451.
- The upstream issue on focus hitches was read through a summarizing fetch, not directly.
- The producer of the warning and of `foreground.csv`.

---

## 13. Unresolved questions that need a real Windows trial

1. What produces the warning, and does it react to movement, to a click, or to focus?
2. With the cap off, does focus loss alone change frame time on this PC, and by how much, per ray-tracing preset? (The equivalence trial.)
3. Does `PresentMode` stay the same when another window takes focus without overlapping the game? What does it become under partial overlap, full cover, the task switcher and second-monitor video?
4. Does the video memory budget step when focus changes, and does BUNT's memory policy then trim or evict inside the lap?
5. Is there a hitch at each focus transition, as upstream reports?
6. Does hardware-accelerated GPU scheduling change the answer to question 2 when the focused program uses the GPU?
7. Do the throttling and timer opt-outs hold when the window is covered or minimized?
8. Does a pause opened by a physical button during a detached lap pass today's checks?
9. Does XInput or SDL still deliver pad input to an unfocused BUNT on this Windows build? The code asks for it; Microsoft's XInput note says the system gates on focus.
10. Are any Radeon features that react to input active for the engine executable?
11. What is the run-to-run noise (A/A) at 20 and at 50 m/s, capped and uncapped? It sets every sample size in this report.
12. How much does PresentMon cost on this PC, and do its display columns work with this driver?
13. Does the engine's meter agree with PresentMon within one frame per edge over a full lap?
14. Does the monitor sleep during a long unfocused run with an idle operator, and what happens to presentation then?
15. Does the title's traffic and crowd vary enough between identical runs to matter?
16. Can a benchmark launch have frame warp enabled?

---

## Sources

BUNT at `703aff4925589195a9a1145e29b9709be2002028`, upstream Jaxe at `6fa3d3b95ef04e69f30d92e2e6f45ae301b0388c`, Vicity at `9f67fe2cbfff1b89cf300c9ad81e25538dc41e9a`, PresentMon at `02aa0982242107ff8241bf05e814ffea397663be`, CapFrameX at `46f7632635c42618b958417e90d0a9fd4fa02134`, OCAT at `a7652f6ecb313342a7be05b6ba8d030452aa0600`, QFV at `72f5484969f27368f367fdb7564ebb40e36271f6`. Microsoft documentation was read from Microsoft's public documentation repositories because the documentation site was not reachable during this research; the links point at the published pages.

Literature used for section 5.5: Mytkowicz and others, "Producing Wrong Data Without Doing Anything Obviously Wrong!" ([doi][l-mytko]); Kalibera and Jones, "Rigorous Benchmarking in Reasonable Time" ([doi][l-kali]); Georges and others, "Statistically Rigorous Java Performance Evaluation" ([doi][l-georges]); Chen and Revels, "Robust benchmarking in noisy environments" ([arXiv][l-chen]); Curtsinger and Berger, "Stabilizer" ([doi][l-stab]); Schuirmann on two one-sided tests ([doi][l-tost]); Lakens, "Equivalence Tests" ([doi][l-lakens]); Hodges and Lehmann ([doi][l-hl]); Kuensch on the block bootstrap ([doi][l-kunsch]); Hyndman and Fan, "Sample Quantiles in Statistical Packages" ([doi][l-hf]). Bibliographic details were checked by search; the summaries of what each shows come from abstracts and prior knowledge, not a fresh reading of the full texts.

[b-fly-head]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly.rs#L1-L28
[b-route]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly.rs#L62-L72
[b-fly-done]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly.rs#L282-L295
[b-fly-pad]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly.rs#L321-L348
[b-fly-taps]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly.rs#L631-L638
[b-fly-pace]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly.rs#L1696-L1699
[b-fly-drift]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly.rs#L1752-L1771
[b-fly-valid]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly.rs#L1911-L1913
[b-cam-accept]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly/camera.rs#L58-L63
[b-cam-hook]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/benchfly/camera.rs#L178-L202
[b-in-overlay]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/gameinput.rs#L1339-L1346
[b-in-warp]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/gameinput.rs#L1354-L1355
[b-in-xinput]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/gameinput.rs#L2332-L2367
[b-in-keys]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/gameinput.rs#L2421-L2457
[b-sdl-bg]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/gameinput/sdl.rs#L90-L92
[b-mouse-want]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/gameinput/native_mouse.rs#L705-L707
[b-mouse-reg]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/gameinput/native_mouse.rs#L1513-L1535
[b-mouse-unfocus]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/gameinput/native_mouse.rs#L1841-L1857
[b-life-kill]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/lifecycle.rs#L338-L343
[b-life-move]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/modules/lifecycle.rs#L356-L359
[b-frame-bg]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/frame.rs#L190-L201
[b-frame-hold]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/frame.rs#L268-L287
[b-frame-call]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/frame.rs#L517-L519
[b-awake]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/display_awake.rs#L1-L7
[b-stall]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/stall.rs#L326-L337
[b-qos]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-hle/src/runtime.rs#L274-L300
[b-meter]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/host.rs#L18753-L18762
[b-latency]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/host.rs#L19644-L19656
[b-present-result]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/host.rs#L20435-L20462
[b-budget]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/host.rs#L20528-L20540
[b-hw-fg]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/overlay/threads.rs#L135-L141
[b-perf-head]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/perflog.rs#L1-L20
[b-perf-cols]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/perflog.rs#L129-L135
[b-perf-rank]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/perflog.rs#L187-L193
[b-perf-open]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/perflog.rs#L281-L318
[b-watch-cpu]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/bench-watch.ps1#L7-L26
[b-watch-kill]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/bench-watch.ps1#L28-L35
[b-watch-csv]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/bench-watch.ps1#L42
[b-watch-detached]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/bench-watch.ps1#L49-L53
[b-watch-score]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/bench-watch.ps1#L61-L71
[b-ps-defaults]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/jaxe.ps1#L514
[b-ps-tune]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/jaxe.ps1#L798
[b-ps-env]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/jaxe.ps1#L1953-L1955
[b-ps-bench]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/jaxe.ps1#L2259-L2283
[b-ps-preset]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/release/jaxe.ps1#L4648-L4658
[b-tauri-preset]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/launcher/src-tauri/src/tune/bench.rs#L28-L85
[b-tauri-game]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/launcher/src-tauri/src/tune/game.rs#L78-L141
[b-tauri-job]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/launcher/src-tauri/src/tune/held.rs#L1-L5
[b-tauri-csv]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/launcher/src-tauri/src/tune/score.rs#L199-L207
[b-tauri-tune]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/launcher/src/strings/tune.json#L7
[b-proto-owner]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/.agents/skills/jaxe-performance/references/protocol.md#L8
[b-proto-score]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/.agents/skills/jaxe-performance/references/protocol.md#L47
[b-proto-cli]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/.agents/skills/jaxe-performance/references/protocol.md#L17
[b-cmp-metrics]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/.agents/skills/jaxe-performance/scripts/compare.py#L129-L140
[b-cmp-block]: https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/.agents/skills/jaxe-performance/scripts/compare.py#L398-L415
[u-proto]: https://github.com/JaxeMaster/Jaxe/blob/6fa3d3b95ef04e69f30d92e2e6f45ae301b0388c/.agents/skills/jaxe-performance/references/protocol.md#L3-L8
[u-flyby]: https://github.com/JaxeMaster/Jaxe/blob/6fa3d3b95ef04e69f30d92e2e6f45ae301b0388c/tools/flyby_legs.py#L164-L172
[u-trials]: https://github.com/JaxeMaster/Jaxe/blob/6fa3d3b95ef04e69f30d92e2e6f45ae301b0388c/docs/graphics-trials.md#L19
[u-549]: https://github.com/JaxeMaster/Jaxe/issues/549
[v-readme]: https://github.com/saka-at/vicity/blob/9f67fe2cbfff1b89cf300c9ad81e25538dc41e9a/tools/gate/README.md#L807-L821
[v-fg]: https://github.com/saka-at/vicity/blob/9f67fe2cbfff1b89cf300c9ad81e25538dc41e9a/tools/gate/gate.ps1#L1786-L1806
[v-window]: https://github.com/saka-at/vicity/blob/9f67fe2cbfff1b89cf300c9ad81e25538dc41e9a/tools/gate/gate.ps1#L2599-L2600
[v-cpu]: https://github.com/saka-at/vicity/blob/9f67fe2cbfff1b89cf300c9ad81e25538dc41e9a/tools/gate/checks.ps1#L109-L122
[v-pinned]: https://github.com/saka-at/vicity/blob/9f67fe2cbfff1b89cf300c9ad81e25538dc41e9a/launcher/src-tauri/src/bench.rs#L58-L66
[v-record]: https://github.com/saka-at/vicity/blob/9f67fe2cbfff1b89cf300c9ad81e25538dc41e9a/crates/vicity-hle/src/modules/gameinput/record.rs#L1-L22
[v-norerun]: https://github.com/saka-at/vicity/blob/9f67fe2cbfff1b89cf300c9ad81e25538dc41e9a/tools/gate/README.md#L1103
[v-ttest]: https://github.com/saka-at/vicity/blob/9f67fe2cbfff1b89cf300c9ad81e25538dc41e9a/tools/vicity-gate/src/compare.rs#L722-L790
[p-cols]: https://github.com/GameTechDev/PresentMon/blob/02aa0982242107ff8241bf05e814ffea397663be/PresentMon/CsvOutput.cpp#L534-L679
[p-strings]: https://github.com/GameTechDev/PresentMon/blob/02aa0982242107ff8241bf05e814ffea397663be/PresentMon/CsvOutput.cpp#L25-L80
[p-modes]: https://github.com/GameTechDev/PresentMon/blob/02aa0982242107ff8241bf05e814ffea397663be/README-ConsoleApplication.md#L135-L145
[p-occluded]: https://github.com/GameTechDev/PresentMon/blob/02aa0982242107ff8241bf05e814ffea397663be/PresentData/PresentMonTraceConsumer.cpp#L2919-L2940
[p-input]: https://github.com/GameTechDev/PresentMon/blob/02aa0982242107ff8241bf05e814ffea397663be/PresentData/PresentMonTraceConsumer.cpp#L1859-L1900
[p-lost]: https://github.com/GameTechDev/PresentMon/blob/02aa0982242107ff8241bf05e814ffea397663be/PresentMon/MainThread.cpp#L448-L459
[cx-stats]: https://github.com/CXWorld/CapFrameX/blob/46f7632635c42618b958417e90d0a9fd4fa02134/source/CapFrameX.Statistics.NetStandard/FrametimeStatisticProvider.cs#L250-L421
[cx-agg]: https://github.com/CXWorld/CapFrameX/blob/46f7632635c42618b958417e90d0a9fd4fa02134/source/CapFrameX.Overlay/OverlayService.cs#L587-L687
[cx-amd]: https://github.com/CXWorld/CapFrameX/blob/46f7632635c42618b958417e90d0a9fd4fa02134/source/CapFrameX.PresentMonInterface/PresentMon/README.md#L79-L95
[o-pct]: https://github.com/GPUOpen-Tools/ocat/blob/a7652f6ecb313342a7be05b6ba8d030452aa0600/PresentMonInterface/Recording.cpp#L726-L739
[o-fg]: https://github.com/GPUOpen-Tools/ocat/blob/a7652f6ecb313342a7be05b6ba8d030452aa0600/PresentMonInterface/Recording.cpp#L482-L536
[q-gate]: https://github.com/lewisdoesstuff/qfv/blob/72f5484969f27368f367fdb7564ebb40e36271f6/crates/victory-hle/src/modules/gameinput.rs#L770-L778
[q-bench]: https://github.com/lewisdoesstuff/qfv/blob/72f5484969f27368f367fdb7564ebb40e36271f6/crates/victory-gpu/src/bench.rs#L1-L30
[d-gate]: https://github.com/dolphin-emu/dolphin/blob/fdecfb02c4733486168000e755ba73d2126bcb85/Source/Core/Core/Core.cpp#L1034-L1044
[r-gate]: https://github.com/RPCS3/rpcs3/blob/127867be7ace3eb40b2bdc0ac0b2e75bfedce18b/rpcs3/Emu/Cell/Modules/cellPad.cpp#L353-L358
[c-ab]: https://github.com/hacktymusprime/ctavi/blob/a98b83e08ecd04d18476d6ed27d1a89e68ab2e8d/docs/ab-testing.md#L7-L111
[rv-bench]: https://github.com/VictoryX-dev/Revive/blob/6372f99a46f3cc4913157121d01b4a4e1518d7b4/docs/BENCHMARKING.md#L37-L74
[s-check]: https://github.com/HyperExtendedReality/strata/blob/da9b727bcdf0e30bb03f98ee43d2b8cc48622a51/tools/bench-check.py#L19-L56
[m-rawinput]: https://learn.microsoft.com/windows/win32/api/winuser/ns-winuser-rawinputdevice
[m-residency]: https://learn.microsoft.com/windows/win32/direct3d12/residency
[m-gpusched]: https://learn.microsoft.com/windows-hardware/drivers/ddi/d3dkmddi/nc-d3dkmddi-dxgkddi_setcontextschedulingproperties
[m-bands]: https://learn.microsoft.com/windows-hardware/drivers/ddi/d3dkmddi/ns-d3dkmddi-_dxgkarg_setupprioritybands
[m-boost]: https://learn.microsoft.com/windows/win32/procthread/priority-boosts
[m-qos]: https://learn.microsoft.com/windows/win32/procthread/quality-of-service
[m-timer]: https://learn.microsoft.com/windows/win32/api/timeapi/nf-timeapi-timebeginperiod
[m-flip]: https://learn.microsoft.com/windows/win32/direct3ddxgi/for-best-performance--use-dxgi-flip-model
[m-status]: https://learn.microsoft.com/windows/win32/direct3ddxgi/dxgi-status
[m-error]: https://learn.microsoft.com/windows/win32/direct3ddxgi/dxgi-error
[m-rdp]: https://learn.microsoft.com/en-us/troubleshoot/windows-server/remote/frame-rate-limited-to-30-fps
[a-chill]: https://www.amd.com/en/resources/support-articles/faqs/DH-033.html
[a-boost]: https://www.amd.com/en/resources/support-articles/faqs/DH3-033.html
[l-mytko]: https://doi.org/10.1145/1508244.1508275
[l-kali]: https://doi.org/10.1145/2464157.2464160
[l-georges]: https://doi.org/10.1145/1297027.1297033
[l-chen]: https://arxiv.org/abs/1608.04295
[l-stab]: https://doi.org/10.1145/2451116.2451141
[l-tost]: https://doi.org/10.1007/BF01068419
[l-lakens]: https://doi.org/10.1177/1948550617697177
[l-hl]: https://doi.org/10.1214/aoms/1177704172
[l-kunsch]: https://doi.org/10.1214/aos/1176347265
[l-hf]: https://doi.org/10.1080/00031305.1996.10473566
