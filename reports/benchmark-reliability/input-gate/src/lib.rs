//! A scoped input policy for one benchmark instance (research prototype, not wired in).
//!
//! Where it would sit: between the host's input and the scripted presses, inside the
//! benchmark process only. In BUNT at 703aff4 that is `Hub::poll` in
//! `crates/jaxe-hle/src/modules/gameinput.rs` before `menu_input`, or a `Source` wrapper
//! under `script::wrap`, so that `benchfly::pad_hold` and input scripts still apply on top.
//!
//! What it does while a benchmark owns its camera and controls: the title gets a pad at
//! rest, no keys and no mouse, plus whatever the benchmark scripts. Nothing outside this
//! process changes: no hook, no injected input, no forced focus, no locked desktop. The
//! operator's mouse and keyboard keep working everywhere else, and the cursor is never
//! confined while the gate is armed or the window lacks focus.
//!
//! It ends by itself: on completion, cancellation, a crash path that runs `release`, a
//! lost lease (the driver stopped renewing it), the stop chord, or the window's close.
//! Only counts are kept. No key, button, position or text is stored.

pub const PADS: usize = 4;
/// Either Ctrl, either Shift and End, held this long with the game in front.
pub const STOP_HOLD_MS: u64 = 1000;
const CTRL: [u8; 3] = [0x11, 0xA2, 0xA3];
const SHIFT: [u8; 3] = [0x10, 0xA0, 0xA1];
const END: u8 = 0x23;

/// The same fields as the engine's `PadState`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    pub buttons: u32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}

impl PadState {
    fn pressed(&self) -> bool {
        let axes = [self.left_trigger, self.right_trigger, self.left_x, self.left_y, self.right_x, self.right_y];
        self.buttons != 0 || axes.iter().any(|v| v.abs() > 0.25)
    }
}

/// What the host reports for one poll.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Physical {
    pub pads: [Option<PadState>; PADS],
    /// Virtual keys held. The engine already reads none without focus.
    pub keys: Vec<u8>,
    pub mouse_active: bool,
    /// A window of this process is the foreground window.
    pub focused: bool,
}

/// What the benchmark itself presses (the engine's `pad_hold`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scripted {
    pub buttons: u32,
    pub left_y: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    Completed,
    Cancelled,
    Crashed,
    LeaseLost,
    StopHeld,
    WindowClosed,
}

/// Aggregates only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub polls_armed: u64,
    pub pad_withheld: u64,
    pub keys_withheld: u64,
    pub mouse_withheld: u64,
    /// Polls of a benchmark run where physical input went to the title (gate not armed).
    pub reached_title: u64,
    pub focus_changes: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub pads: [Option<PadState>; PADS],
    pub keys: Vec<u8>,
    /// Whether mouse look and clicks may reach the title this poll.
    pub mouse_allowed: bool,
    /// Whether the game may confine and hide the cursor this poll.
    pub cursor_capture_allowed: bool,
    /// The operator asked to stop: the driver ends the run and keeps its evidence.
    pub stop: bool,
}

pub struct Gate {
    benchmark: bool,
    lease_until_ms: Option<u64>,
    lease_ms: u64,
    stop_since_ms: Option<u64>,
    focused_before: Option<bool>,
    released: Option<Release>,
    counters: Counters,
}

impl Gate {
    /// `benchmark`: the process was started as a benchmark (`JAXE_DRIVE_BENCH=1`).
    pub fn new(benchmark: bool) -> Self {
        Self { benchmark, lease_until_ms: None, lease_ms: 0, stop_since_ms: None, focused_before: None, released: None, counters: Counters::default() }
    }

    /// The benchmark takes its controls. Refused outside a benchmark process.
    pub fn arm(&mut self, now_ms: u64, lease_ms: u64) -> bool {
        if !self.benchmark || lease_ms == 0 {
            return false;
        }
        self.lease_ms = lease_ms;
        self.lease_until_ms = Some(now_ms + lease_ms);
        self.released = None;
        true
    }

    /// The driver is alive and still wants its controls.
    pub fn renew(&mut self, now_ms: u64) {
        if self.lease_until_ms.is_some() {
            self.lease_until_ms = Some(now_ms + self.lease_ms);
        }
    }

    /// Normal input from the next poll on. The first reason is kept.
    pub fn release(&mut self, why: Release) {
        if self.lease_until_ms.take().is_some() {
            self.released = Some(why);
        }
        self.stop_since_ms = None;
    }

    pub fn armed(&self) -> bool {
        self.lease_until_ms.is_some()
    }

    pub fn released(&self) -> Option<Release> {
        self.released
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }

    pub fn poll(&mut self, now_ms: u64, host: &Physical, scripted: Scripted) -> Output {
        if self.focused_before.replace(host.focused).is_some_and(|before| before != host.focused) {
            self.counters.focus_changes += 1;
        }
        if self.lease_until_ms.is_some_and(|until| now_ms > until) {
            self.release(Release::LeaseLost);
        }
        let any_pad = host.pads.iter().flatten().any(PadState::pressed);
        let mut out = if self.armed() {
            self.counters.polls_armed += 1;
            self.counters.pad_withheld += u64::from(any_pad);
            self.counters.keys_withheld += u64::from(!host.keys.is_empty());
            self.counters.mouse_withheld += u64::from(host.mouse_active);
            let held = |set: &[u8]| host.keys.iter().any(|k| set.contains(k));
            let chord = host.focused && held(&CTRL) && held(&SHIFT) && host.keys.contains(&END);
            let since = if chord { Some(*self.stop_since_ms.get_or_insert(now_ms)) } else { None };
            self.stop_since_ms = since;
            let stop = since.is_some_and(|s| now_ms - s >= STOP_HOLD_MS);
            if stop {
                self.release(Release::StopHeld);
            }
            // One pad at rest stays connected, so a controller that goes or comes shows
            // the title no device change.
            let mut pads = [None; PADS];
            pads[0] = Some(PadState::default());
            Output { pads, keys: Vec::new(), mouse_allowed: false, cursor_capture_allowed: false, stop }
        } else {
            let touched = any_pad || (host.focused && (!host.keys.is_empty() || host.mouse_active));
            self.counters.reached_title += u64::from(self.benchmark && touched);
            let mut pads = host.pads;
            if self.benchmark && pads[0].is_none() {
                pads[0] = Some(PadState::default());
            }
            let keys = if host.focused { host.keys.clone() } else { Vec::new() };
            Output { pads, keys, mouse_allowed: host.focused, cursor_capture_allowed: host.focused, stop: false }
        };
        if let Some(pad) = out.pads[0].as_mut() {
            pad.buttons |= scripted.buttons;
            if let Some(y) = scripted.left_y {
                pad.left_y = y.clamp(-1.0, 1.0);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 0x4;
    const MENU: u32 = 0x1;

    fn host(focused: bool) -> Physical {
        let mut pads = [None; PADS];
        pads[1] = Some(PadState { buttons: MENU, right_x: 0.9, ..PadState::default() });
        Physical { pads, keys: vec![b'W', 0x1B], mouse_active: true, focused }
    }

    #[test]
    fn unarmed_gate_passes_physical_input_and_adds_scripted_presses() {
        let mut gate = Gate::new(true);
        let out = gate.poll(0, &host(true), Scripted { buttons: A, left_y: None });
        assert_eq!(out.pads[1], host(true).pads[1]);
        assert_eq!(out.pads[0], Some(PadState { buttons: A, ..PadState::default() }));
        assert_eq!(out.keys, vec![b'W', 0x1B]);
        assert!(out.mouse_allowed && out.cursor_capture_allowed && !out.stop);
        assert_eq!(gate.counters().reached_title, 1);
    }

    #[test]
    fn armed_gate_withholds_pad_keys_and_mouse_and_keeps_scripted_presses() {
        let mut gate = Gate::new(true);
        assert!(gate.arm(0, 5000));
        let out = gate.poll(10, &host(true), Scripted { buttons: A, left_y: Some(1.0) });
        assert_eq!(out.pads, [Some(PadState { buttons: A, left_y: 1.0, ..PadState::default() }), None, None, None]);
        assert!(out.keys.is_empty());
        assert!(!out.mouse_allowed && !out.cursor_capture_allowed);
        let c = gate.counters();
        assert_eq!((c.pad_withheld, c.keys_withheld, c.mouse_withheld, c.reached_title), (1, 1, 1, 0));
    }

    #[test]
    fn controller_leaving_and_returning_is_no_device_change_for_the_title() {
        let mut gate = Gate::new(true);
        gate.arm(0, 5000);
        let mut seen = Vec::new();
        for (t, plugged) in [(1, true), (2, false), (3, true)] {
            let mut h = Physical { focused: false, ..Physical::default() };
            if plugged {
                h.pads[0] = Some(PadState { left_x: 1.0, ..PadState::default() });
            }
            seen.push(gate.poll(t, &h, Scripted::default()).pads);
        }
        assert!(seen.iter().all(|pads| *pads == [Some(PadState::default()), None, None, None]));
    }

    #[test]
    fn cursor_is_never_confined_without_focus_or_while_armed() {
        let mut gate = Gate::new(true);
        assert!(!gate.poll(0, &host(false), Scripted::default()).cursor_capture_allowed);
        gate.arm(1, 5000);
        assert!(!gate.poll(2, &host(true), Scripted::default()).cursor_capture_allowed);
        assert!(!gate.poll(3, &host(false), Scripted::default()).cursor_capture_allowed);
        assert_eq!(gate.counters().focus_changes, 2);
    }

    #[test]
    fn a_lease_that_is_not_renewed_restores_normal_input() {
        let mut gate = Gate::new(true);
        gate.arm(0, 1000);
        gate.poll(900, &host(true), Scripted::default());
        gate.renew(900);
        assert!(gate.poll(1800, &host(true), Scripted::default()).keys.is_empty());
        let out = gate.poll(1901, &host(true), Scripted::default());
        assert_eq!(gate.released(), Some(Release::LeaseLost));
        assert_eq!(out.keys, vec![b'W', 0x1B]);
        assert!(out.cursor_capture_allowed);
    }

    #[test]
    fn every_release_reason_restores_input_and_the_first_reason_is_kept() {
        for why in [Release::Completed, Release::Cancelled, Release::Crashed, Release::WindowClosed] {
            let mut gate = Gate::new(true);
            gate.arm(0, 60_000);
            assert!(gate.poll(1, &host(true), Scripted::default()).keys.is_empty());
            gate.release(why);
            gate.release(Release::LeaseLost);
            assert_eq!(gate.released(), Some(why));
            assert_eq!(gate.poll(2, &host(true), Scripted::default()).pads[1], host(true).pads[1]);
        }
    }

    #[test]
    fn stop_chord_must_be_held_with_the_game_in_front() {
        let chord = |focused| Physical { keys: vec![0xA2, 0xA0, END], focused, ..Physical::default() };
        let mut gate = Gate::new(true);
        gate.arm(0, 60_000);
        assert!(!gate.poll(0, &chord(true), Scripted::default()).stop);
        assert!(!gate.poll(400, &Physical { focused: true, ..Physical::default() }, Scripted::default()).stop);
        assert!(!gate.poll(500, &chord(true), Scripted::default()).stop);
        assert!(!gate.poll(1400, &chord(true), Scripted::default()).stop);
        assert!(gate.poll(1500, &chord(true), Scripted::default()).stop);
        assert_eq!(gate.released(), Some(Release::StopHeld));
        let mut away = Gate::new(true);
        away.arm(0, 60_000);
        away.poll(0, &chord(false), Scripted::default());
        assert!(!away.poll(5000, &chord(false), Scripted::default()).stop);
        assert!(away.armed());
    }

    #[test]
    fn the_gate_cannot_arm_outside_a_benchmark_process() {
        let mut gate = Gate::new(false);
        assert!(!gate.arm(0, 5000));
        let out = gate.poll(1, &host(true), Scripted::default());
        assert_eq!(out.pads, host(true).pads);
        assert_eq!(gate.counters(), Counters { focus_changes: 0, ..Counters::default() });
    }

    #[test]
    fn counters_do_not_depend_on_which_keys_were_pressed() {
        let count = |keys: Vec<u8>| {
            let mut gate = Gate::new(true);
            gate.arm(0, 5000);
            gate.poll(1, &Physical { keys, focused: true, ..Physical::default() }, Scripted::default());
            gate.counters()
        };
        assert_eq!(count(vec![b'P', b'A', b'S', b'S']), count(vec![0x70]));
    }
}
