//! Whose work fills the processors: `BUNT_CPU_SAMPLES=1`, a count by samples.
//!
//! On a processor with few cores a frame is as long as all threads' work together, not as long as
//! the longest chain. Nothing told whose work that is. With the switch a thread of ours looks where
//! each busy thread stands, 30 times a second, and writes every 30 s: each kind of thread with its
//! processor time a frame and the modules it was in, the functions that took the most, and the
//! title's functions with all that they called. No right of an administrator is needed for it.
//!
//! How long a thread ran is Windows' own count, second by second. The looks only share it out among
//! the places where the thread was seen at work, so a thread that waits for a processor does not
//! count as more than it got. One that stands in a wait is not at work. Time of a thread that was
//! never seen at work is told apart.
//!
//! A look holds the thread while its registers and its stack are copied ([`Stacks`]), some tens of
//! microseconds, and takes about a tenth of one core in all: for a lap that counts, not for one
//! that is timed. Off, no thread is started.
//!
//! The title's threads have no names. They are told by the function their work begins in. The idea
//! is the sampler of Suspect (`prof.rs`, GPL-3.0-or-later); this is written anew on the freeze
//! watcher's reader.

use std::collections::HashMap;
use std::sync::Once;
use std::time::{Duration, Instant};

use super::stacks::{Stacks, call, place};

/// Frames told of a thread. The title's jobs lie some 30 deep.
const DEEP: usize = 96;
/// A thread that ran less than this in a second is not looked at (100 ns).
const BUSY: u64 = 20_000;
/// Threads in one look at the most.
const MOST: usize = 64;
const REPORT: Duration = Duration::from_secs(30);
/// Lines of a table.
const LINES: usize = 40;

/// Functions of the title that other ports wrote anew or count among its hottest, by a place in each (build 1.0.2.1).
/// What they take is told however little it is, so that one drive says which of them are worth it here. (Mandy
/// `crates/leonida-sooner`, larp-more-better `crates/larp-recomp`, Coroq `title_opt/native_jobs.rs`.)
const ALSO: [(u64, &str); 23] = [
    (0x4E5_3AD0, "task ends"),
    (0x4E5_4025, "task starts"),
    (0x4DE_9760, "hidden: meshes"),
    (0x4DE_98B0, "hidden: a triangle"),
    (0x528_36E0, "hidden: small"),
    (0x528_3BF0, "hidden: large"),
    (0x54C_03E0, "balls"),
    (0x51B_CB40, "curve: length"),
    (0x51B_D050, "curve: nearest"),
    (0x51B_CD80, "curve: nearest by points"),
    (0x54A_27D0, "curve: along"),
    (0x4F3_C8C0, "keys"),
    (0x4B40, "lock"),
    (0x3_1E30, "bump allocator"),
    (0x507_0530, "detail scale"),
    (0x1D_7580, "shader parameters"),
    (0x4_7DC0, "index lookup"),
    (0x55A_E100, "buckets"),
    (0x4D9_D9F0, "queue: take"),
    (0x4D9_ED60, "streaming bit"),
    (0x4DA_8BD0, "material bound"),
    (0x4DA_9EC0, "slots cleared"),
    (0x3_3CC0, "vertex streams"),
];

/// Milliseconds between two looks: 30 for an on word, 5 to 200 if said.
fn asked(value: Option<&str>) -> Option<u64> {
    match value?.trim() {
        "1" | "on" | "true" | "yes" => Some(30),
        other => other.parse().ok().filter(|ms| (5..=200).contains(ms)),
    }
}

/// At the first present.
pub(crate) fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let Some(every) = asked(std::env::var("BUNT_CPU_SAMPLES").ok().as_deref()) else {
            return;
        };
        let started = std::thread::Builder::new().name("bunt-samples".into()).spawn(move || run(every));
        tracing::info!(every_ms = every, started = started.is_ok(), "processor by samples (BUNT_CPU_SAMPLES)");
    });
}

fn run(every: u64) {
    // A thread is held while this one works: nobody may put this one off its processor then.
    // SAFETY: this thread's own priority.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let mut samples = Samples::new(crate::titlewaits::title());
    samples.second(&crate::overlay::threads::threads());
    let (mut second, mut report, mut frame) = (Instant::now(), Instant::now(), crate::frame::current());
    let mut turn = 0u64;
    loop {
        turn += 1;
        // (Uneven, so as not to keep step with the frames.)
        std::thread::sleep(Duration::from_millis(every - every / 4 + turn * 7 % (every / 2 + 1)));
        samples.look();
        if second.elapsed() >= Duration::from_secs(1) {
            second = Instant::now();
            samples.second(&crate::overlay::threads::threads());
        }
        if report.elapsed() >= REPORT {
            let now = crate::frame::current();
            for line in samples.report(now - frame, report.elapsed()) {
                tracing::info!("processor by samples: {line}");
            }
            (report, frame) = (Instant::now(), now);
            samples.again(crate::titlewaits::title());
        }
    }
}

/// A function, by where it begins (or the 16 bytes around a place that no function covers).
type Function = u64;

struct Seen {
    at: Function,
    /// The innermost function of the title, if it stands in none.
    within: Option<Function>,
    /// Every function of the title on the stack.
    title: Vec<Function>,
}

#[derive(Default)]
struct Kind {
    threads: Vec<u32>,
    us: f64,
    modules: HashMap<String, f64>,
}

struct Samples {
    /// Where the title's image lies, and its size.
    image: [usize; 2],
    stacks: Stacks,
    /// Windows' count of each thread's time at the last second (100 ns).
    times: HashMap<u32, u64>,
    busy: Vec<u32>,
    /// Where each thread was seen at work since.
    seen: HashMap<u32, Vec<Seen>>,
    /// The name of its kind.
    kinds: HashMap<u32, String>,
    calls: HashMap<u64, Option<&'static str>>,
    names: HashMap<Function, String>,
    looks: u64,
    unseen: f64,
    by_kind: HashMap<String, Kind>,
    places: HashMap<(Function, Option<Function>), HashMap<String, f64>>,
    title: HashMap<Function, f64>,
}

impl Samples {
    fn new(image: [usize; 2]) -> Self {
        Self {
            image,
            stacks: Stacks::deep(DEEP),
            times: HashMap::new(),
            busy: Vec::new(),
            seen: HashMap::new(),
            kinds: HashMap::new(),
            calls: HashMap::new(),
            names: HashMap::new(),
            looks: 0,
            unseen: 0.0,
            by_kind: HashMap::new(),
            places: HashMap::new(),
            title: HashMap::new(),
        }
    }

    /// The counts begin anew.
    fn again(&mut self, image: [usize; 2]) {
        (self.image, self.looks, self.unseen) = (image, 0, 0.0);
        self.by_kind.clear();
        self.places.clear();
        self.title.clear();
    }

    fn look(&mut self) {
        self.looks += 1;
        let (n, from) = (self.busy.len(), self.looks as usize * MOST);
        for i in 0..n.min(MOST) {
            let thread = self.busy[(from + i) % n];
            let frames = self.stacks.of(thread);
            self.saw(thread, &frames);
        }
    }

    fn in_title(&self, at: u64) -> bool {
        at >= self.image[0] as u64 && at - (self.image[0] as u64) < self.image[1] as u64
    }

    /// `frames` of a thread, innermost first.
    fn saw(&mut self, thread: u32, frames: &[u64]) {
        let Some(&at) = frames.first() else { return };
        let title: Vec<Function> = frames
            .iter()
            .enumerate()
            .filter(|(_, at)| self.in_title(**at))
            // (A return address can be the first byte behind its function.)
            .map(|(i, &at)| begin(at - u64::from(i != 0)))
            .collect();
        // (Of a deeper stack the outer end is missing: another look tells.)
        if frames.len() < DEEP && !self.kinds.contains_key(&thread) {
            let name = crate::overlay::threads::name_of(thread);
            // The outermost is the same for all: it starts threads.
            let of = title.iter().rev().find(|f| Some(*f) != title.last()).or(title.last());
            let kind = match (name.trim_end_matches(|c: char| c.is_ascii_digit()), of) {
                ("", Some(&f)) => format!("title thread of {:#x}", f - self.image[0] as u64),
                ("", _) => "no name".to_owned(),
                (name, _) => name.chars().filter(|c| !c.is_control()).take(40).collect(),
            };
            self.kinds.insert(thread, kind);
        }
        if self.calls.entry(at).or_insert_with(|| call(at)).is_some_and(waits) {
            return;
        }
        let within = title.first().copied().filter(|_| !self.in_title(at));
        let mut all = title;
        all.sort_unstable();
        all.dedup();
        self.seen.entry(thread).or_default().push(Seen { at: begin(at), within, title: all });
    }

    /// A second is over: each thread's time of it goes to where the thread was seen.
    fn second(&mut self, now: &[(u32, u64)]) {
        self.busy.clear();
        let mut seen = std::mem::take(&mut self.seen);
        let mut times = HashMap::with_capacity(now.len());
        for &(thread, ran) in now {
            times.insert(thread, ran);
            let Some(before) = self.times.get(&thread) else { continue };
            let new = ran.saturating_sub(*before);
            if new >= BUSY {
                self.busy.push(thread);
            }
            self.share(thread, new as f64 / 10.0, &seen.remove(&thread).unwrap_or_default());
        }
        self.times = times;
        // (The number of one that ended can be another's.)
        let there = &self.times;
        self.kinds.retain(|thread, _| there.contains_key(thread));
    }

    fn share(&mut self, thread: u32, us: f64, seen: &[Seen]) {
        if seen.is_empty() {
            self.unseen += us;
            return;
        }
        let name = self.kinds.get(&thread).map_or("too deep to tell", String::as_str).to_owned();
        let each = us / seen.len() as f64;
        for s in seen {
            let module = self.name(s.at).rsplit_once('+').map_or("no module", |(m, _)| m).to_owned();
            let kind = self.by_kind.entry(name.clone()).or_default();
            kind.us += each;
            *kind.modules.entry(module).or_default() += each;
            if !kind.threads.contains(&thread) {
                kind.threads.push(thread);
            }
            *self.places.entry((s.at, s.within)).or_default().entry(name.clone()).or_default() += each;
            for &f in &s.title {
                *self.title.entry(f).or_default() += each;
            }
        }
    }

    /// `title+0x4e53a50`, `bunt-engine.exe+0x1000`, or the call into Windows it is in.
    fn name(&mut self, f: Function) -> String {
        let (image, title) = (self.image[0] as u64, self.in_title(f));
        self.names
            .entry(f)
            .or_insert_with(|| match call(f) {
                _ if title => format!("title+{:#x}", f - image),
                Some(name) => format!("windows+{name}"),
                None => place(f),
            })
            .clone()
    }

    fn report(&mut self, frames: u64, took: Duration) -> Vec<String> {
        let a_frame = |us: f64| us / 1e3 / frames.max(1) as f64;
        let kinds = sorted(self.by_kind.drain().map(|(name, k)| (k.us, (name, k))));
        // (The sum of nothing is -0.)
        let all = kinds.iter().fold(0.0, |all, k| all + k.0);
        let mut out = vec![format!(
            "{:.1} ms a frame on all threads, {:.1} more of threads never seen at work; {} looks, {frames} frames, {:.0} s",
            a_frame(all), a_frame(self.unseen), self.looks, took.as_secs_f64()
        )];
        for (us, (name, k)) in kinds.into_iter().take(LINES) {
            let modules = sorted(k.modules.into_iter().map(|(m, us)| (us, m)));
            let parts: Vec<_> = modules.iter().take(7).map(|(us, m)| format!("{m} {:.2}", a_frame(*us))).collect();
            out.push(format!("kind {name:?}: {:.2} ms, {} threads: {}", a_frame(us), k.threads.len(), parts.join(", ")));
        }
        let also = ALSO.map(|(at, name)| {
            let f = begin(self.image[0] as u64 + at);
            // (The sum of nothing is -0.)
            let us = self.places.iter().filter(|((at, _), _)| *at == f).flat_map(|(_, by)| by.values()).fold(0.0, |all, us| all + us);
            format!("{name} {:.3}", a_frame(us))
        });
        out.push(format!("in functions others wrote anew: {}", also.join(", ")));
        let places = sorted(self.places.drain().map(|(at, by)| (by.values().sum::<f64>(), (at, by))));
        for (us, ((at, within), by)) in places.into_iter().take(LINES) {
            let most = sorted(by.into_iter().map(|(name, us)| (us, name)));
            let of = within.map(|f| format!(" for {}", self.name(f))).unwrap_or_default();
            out.push(format!("in {}{of}: {:.3} ms, {:?} {:.3}", self.name(at), a_frame(us), most[0].1, a_frame(most[0].0)));
        }
        for (us, f) in sorted(self.title.drain().map(|(f, us)| (us, f))).into_iter().take(2 * LINES) {
            out.push(format!("with all it calls {}: {:.3} ms", self.name(f), a_frame(us)));
        }
        out
    }
}

fn sorted<T>(rows: impl Iterator<Item = (f64, T)>) -> Vec<(f64, T)> {
    let mut rows: Vec<_> = rows.collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    rows
}

fn begin(at: u64) -> Function {
    bunt_core::unwind::entry(at).map_or(at & !0xF, |(image, f)| image + u64::from(f.begin))
}

/// Whether a thread in this call into Windows waits. (One that gives its turn away is at work.)
fn waits(call: &str) -> bool {
    call.contains("Wait") || ["NtDelayExecution", "NtRemoveIoCompletion", "NtUserGetMessage"].iter().any(|c| call.starts_with(c))
}

#[cfg(test)]
mod tests;
