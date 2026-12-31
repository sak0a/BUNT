//! Even steps of the title's clocks (`JAXE_EVEN_STEP`, off unless asked).
//!
//! Once a frame the title moves its clocks by the time since it did so last, taken as its update
//! thread begins. A picture is shown when the card is done with it, a frame or more later. While
//! the card has a frame ahead to work on the pictures come evenly even where that thread is held
//! up for some milliseconds: the title calls late, then early until it has caught up. Its steps
//! follow the calls. So one picture shows twice the usual movement and the next ones half of it,
//! and that is seen as a jerk although no picture was late.
//!
//! With `1` a step is the usual one of the last frames ([`Even`]). What the calls took more or
//! less is owed and paid back a little with each step, so the title's time stays that of the
//! clock, [`OWED`] apart at most. A stop of [`BREAK`] or more is passed on as it is, with what is
//! owed. The frames, what is drawn in them and when they begin stay as they were.
//!
//! With `report` as well as with `1` a line every ten seconds says how far the steps were from the
//! times between the pictures, as the title takes them and evened: one drive tells both.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12Fence;

pub const SWITCH: &str = "JAXE_EVEN_STEP";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Mode {
    Off,
    /// The title keeps its own steps.
    Report,
    On,
}

impl Mode {
    fn of(asked: Option<&str>) -> Mode {
        match asked.map(str::trim) {
            Some("1" | "on") => Mode::On,
            Some("report") => Mode::Report,
            _ => Mode::Off,
        }
    }
}

/// What the environment asks for, before the title's clocks are held.
pub fn asked() -> Mode {
    Mode::of(std::env::var(SWITCH).ok().as_deref())
}

static MODE: AtomicU32 = AtomicU32::new(Mode::Off as u32);

/// The title's clocks go by [`stepped`] from now on.
pub fn held(mode: Mode) {
    MODE.store(mode as u32, Relaxed);
}

/// A step of this many seconds or more is a stop of the game's, not a late call.
const BREAK: f64 = 0.050;
/// The most the title's time may be behind or ahead.
const OWED: f64 = 0.025;
/// So many frames say what is usual, their median. Until there are [`FEWEST`] nothing is evened.
const KEPT: usize = 9;
const FEWEST: usize = 5;
/// The part of what is owed that goes with a step, and the part of a usual step it is at most.
const PAID: f64 = 0.1;

/// The steps given out for those the title took. In seconds.
#[derive(Default)]
struct Even {
    last: VecDeque<f64>,
    owed: f64,
}

impl Even {
    fn step(&mut self, took: f64) -> f64 {
        if !(took > 0.0 && took < BREAK) {
            self.last.clear();
            return (took + std::mem::take(&mut self.owed)).max(0.0);
        }
        if self.last.len() == KEPT {
            self.last.pop_front();
        }
        self.last.push_back(took);
        self.owed += took;
        let step = if self.last.len() < FEWEST {
            self.owed
        } else {
            let mut sorted: Vec<f64> = self.last.iter().copied().collect();
            sorted.sort_by(f64::total_cmp);
            let usual = sorted[sorted.len() / 2];
            let most = usual * PAID;
            let step = usual + ((self.owed - usual) * PAID).clamp(-most, most);
            // What is owed beyond the limit goes at once.
            let left = self.owed - step;
            step + left - left.clamp(-OWED, OWED)
        };
        // (No clock goes back.)
        let step = step.max(0.0);
        self.owed -= step;
        step
    }
}

/// A frame's step: how many pictures had been sent when it was taken, and in milliseconds what the
/// title took and what it is evened.
#[derive(Clone, Copy)]
struct Step {
    pictures: u64,
    took: f64,
    even: f64,
}

struct State {
    even: Even,
    /// The last one asked for: the title moves several clocks by the same step.
    last: Option<(f32, Instant, f32)>,
    steps: Vec<Step>,
    told: Instant,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

/// The clocks of one frame are moved within this time.
const ONE_FRAME: Duration = Duration::from_millis(2);
const TOLD: Duration = Duration::from_secs(10);

/// The title is about to move one of its clocks by `took` seconds: by how many it is to.
pub fn stepped(took: f32) -> f32 {
    let mode = MODE.load(Relaxed);
    if mode == Mode::Off as u32 {
        return took;
    }
    let now = Instant::now();
    let mut state = lock(&STATE);
    let s = state.get_or_insert_with(|| State { even: Even::default(), last: None, steps: Vec::new(), told: now });
    let even = match s.last {
        Some((was, at, even)) if was.to_bits() == took.to_bits() && now.duration_since(at) < ONE_FRAME => even,
        _ => {
            let even = s.even.step(f64::from(took)) as f32;
            s.last = Some((took, now, even));
            let ms = |s: f32| f64::from(s) * 1e3;
            s.steps.push(Step { pictures: PICTURES.load(Relaxed), took: ms(took), even: ms(even) });
            if now.duration_since(s.told) >= TOLD {
                s.told = now;
                let (steps, owed) = (std::mem::take(&mut s.steps), s.even.owed * 1e3);
                // (Those whose pictures are still to come are left out.)
                tell(&steps, &lock(&SHOWN), owed);
            }
            even
        }
    };
    if mode == Mode::On as u32 { even } else { took }
}

/// The pictures sent so far, by the presenter's fence.
static PICTURES: AtomicU64 = AtomicU64::new(0);

/// By a picture's number the time since the one before it, in milliseconds, as the card was done.
#[derive(Default)]
struct Shown {
    last: Option<(u64, Instant)>,
    took: VecDeque<(u64, f64)>,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown { last: None, took: VecDeque::new() });

impl Shown {
    /// The card is done with picture `number`.
    fn done(&mut self, number: u64, at: Instant) {
        const KEPT: usize = 4096;
        match self.last.replace((number, at)) {
            Some((last, then)) if last + 1 == number => {
                if self.took.len() == KEPT {
                    self.took.pop_front();
                }
                self.took.push_back((number, at.duration_since(then).as_secs_f64() * 1e3));
            }
            // Another swap chain, with a fence of its own.
            Some((last, _)) if last >= number => self.took.clear(),
            _ => {}
        }
    }

    fn of(&self, number: u64) -> Option<f64> {
        let at = self.took.binary_search_by_key(&number, |p| p.0).ok()?;
        Some(self.took[at].1)
    }
}

/// `fence` was told to reach `number` behind that picture. A thread of ours notes when it does.
pub(crate) fn sent(fence: &ID3D12Fence, number: u64) {
    if MODE.load(Relaxed) == Mode::Off as u32 {
        return;
    }
    PICTURES.store(number, Relaxed);
    struct Sent(ID3D12Fence, u64);
    // SAFETY: a fence is free-threaded.
    unsafe impl Send for Sent {}
    static WATCH: OnceLock<Option<Mutex<Sender<Sent>>>> = OnceLock::new();
    let watch = WATCH.get_or_init(|| {
        let (to, sent) = std::sync::mpsc::channel::<Sent>();
        let watch = move || {
            use windows::Win32::System::Threading as host;
            // SAFETY: this thread's own priority, and an event that is its own.
            let event = unsafe {
                let _ = host::SetThreadPriority(host::GetCurrentThread(), host::THREAD_PRIORITY_HIGHEST);
                host::CreateEventW(None, false, false, None)
            };
            let Ok(event) = event else { return };
            for Sent(fence, number) in sent {
                // SAFETY: a live fence and this thread's event, one wait at a time.
                let done = unsafe {
                    fence.GetCompletedValue() >= number
                        || fence.SetEventOnCompletion(number, event).is_ok()
                            && host::WaitForSingleObject(event, 10_000).0 == 0
                };
                if done {
                    lock(&SHOWN).done(number, Instant::now());
                }
            }
        };
        std::thread::Builder::new().name("jaxe-pictures".into()).spawn(watch).ok().map(|_| Mutex::new(to))
    });
    if let Some(watch) = watch {
        let _ = lock(watch).send(Sent(fence.clone(), number));
    }
}

/// How far steps were from the times between the pictures: the mean, and how many were more than
/// 5 ms off. In milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Off {
    frames: u32,
    took: f64,
    even: f64,
    took_far: u32,
    even_far: u32,
}

/// For the picture that is `behind` presents after the one last sent when the step was taken.
fn off(steps: &[Step], shown: &Shown, behind: u64) -> Off {
    const FAR: f64 = 5.0;
    let mut sum = Off::default();
    for s in steps {
        // (A stop is no jerk. Loads and menus are not judged.)
        let Some(shown) = shown.of(s.pictures + behind).filter(|_| s.took < BREAK * 1e3) else { continue };
        let [took, even] = [s.took, s.even].map(|step| (step - shown).abs());
        sum = Off {
            frames: sum.frames + 1,
            took: sum.took + took,
            even: sum.even + even,
            took_far: sum.took_far + u32::from(took > FAR),
            even_far: sum.even_far + u32::from(even > FAR),
        };
    }
    let n = f64::from(sum.frames.max(1));
    Off { took: sum.took / n, even: sum.even / n, ..sum }
}

fn tell(steps: &[Step], shown: &Shown, owed: f64) {
    // The title's update is one frame ahead of its recording, so a step's picture is the second
    // present from there on. The ones beside it are told to check that.
    for behind in 1..=3 {
        let o = off(steps, shown, behind);
        if o.frames == 0 {
            continue;
        }
        tracing::info!(
            behind,
            frames = o.frames,
            off_ms = %format!("{:.2}", o.took),
            even_off_ms = %format!("{:.2}", o.even),
            over_5 = o.took_far,
            even_over_5 = o.even_far,
            owed_ms = %format!("{owed:.1}"),
            "steps of the title's clock against the times between its pictures (JAXE_EVEN_STEP)"
        );
    }
}

#[cfg(test)]
mod tests;
