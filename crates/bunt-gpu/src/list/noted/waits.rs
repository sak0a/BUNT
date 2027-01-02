//! What a submission's wait for its noted lists is made of, and whether the card stood still for it.
//!
//! The report line says how long submissions waited until all their lists were made. Whether that costs a frame anything
//! it cannot say: a submission is mostly sent while the card is still busy with others, some 9 ms ahead of its turn. So
//! for each longer wait ([`WORTH_US`]) is noted whether the graphics queue was near the end of its work by then, and of
//! the list that was made last how long it stood in line, how long its making took and how long before the submission the
//! title had closed it. The question is Bedrock's (420813ba, `larp-gpu/src/list/thin/retient.rs`, GPL-3.0-or-later), which
//! puts the lists that came last in the frames before ahead of all others. Nothing here changes who makes what, or when.

use super::*;
use crate::host::now_us;

/// A shorter wait is not looked at: threads wake no faster.
const WORTH_US: u64 = 100;

/// Of a list since the title began it, in microseconds. Written under the lock of its [`Line`], but for `closed`.
#[derive(Default)]
pub(super) struct Times {
    /// Since when it stands in line ([`now_us`]; 0: it does not).
    given: AtomicU64,
    stood: AtomicU64,
    making: AtomicU64,
    /// When the title closed it, and when the last of its calls was made.
    closed: AtomicU64,
    ended: AtomicU64,
}

impl Times {
    pub(super) fn given(&self) {
        self.given.store(now_us().max(1), Relaxed);
    }

    /// A thread is at it: since when.
    pub(super) fn taken(&self) -> u64 {
        let now = now_us();
        let given = self.given.swap(0, Relaxed);
        if given != 0 {
            self.stood.fetch_add(now.saturating_sub(given), Relaxed);
        }
        now
    }

    /// The thread that is at it since `from` leaves it.
    pub(super) fn made(&self, from: u64) {
        let now = now_us();
        self.making.fetch_add(now.saturating_sub(from), Relaxed);
        self.ended.store(now, Relaxed);
    }

    pub(super) fn closed(&self) {
        self.closed.store(now_us(), Relaxed);
    }

    /// The title begins the list anew. All of it is made.
    pub(super) fn begun(&self) {
        for time in [
            &self.given,
            &self.stood,
            &self.making,
            &self.closed,
            &self.ended,
        ] {
            time.store(0, Relaxed);
        }
    }
}

/// The list made last of a submission that waited.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Last {
    /// Its place among the submission's lists.
    at: usize,
    /// How long before the submission it was closed.
    closed: u64,
    stood: u64,
    making: u64,
}

/// Of lists that a submission waited for since `began` the one made last. None if all were made by then.
fn last<'a>(began: u64, lists: impl Iterator<Item = (usize, &'a Times)>) -> Option<Last> {
    let ended = |t: &Times| t.ended.load(Relaxed);
    let (at, t) = lists
        .filter(|(_, t)| ended(t) >= began)
        .max_by_key(|(_, t)| ended(t))?;
    let [closed, stood, making] = [&t.closed, &t.stood, &t.making].map(|t| t.load(Relaxed));
    Some(Last {
        at,
        closed: began.saturating_sub(closed),
        stood,
        making,
    })
}

/// The waits since the last report line.
#[derive(Default)]
struct Waits {
    waits: u64,
    us: u64,
    /// Those that ended with the graphics queue at its last submission or behind it.
    short: u64,
    short_us: u64,
    /// Sums of the lists made last.
    last: Last,
    longest: Option<Longest>,
}

struct Longest {
    us: u64,
    short: bool,
    last: Last,
    of: usize,
    program: String,
}

static WAITS: Mutex<Option<Waits>> = Mutex::new(None);

impl Waits {
    /// A wait of `us` for `of` lists. `program` names what the one made last ran at its end.
    fn add(
        &mut self,
        us: u64,
        short: bool,
        last: Last,
        of: usize,
        program: impl FnOnce() -> String,
    ) {
        self.waits += 1;
        self.us += us;
        self.short += u64::from(short);
        self.short_us += if short { us } else { 0 };
        self.last.closed += last.closed;
        self.last.stood += last.stood;
        self.last.making += last.making;
        if self.longest.as_ref().is_none_or(|l| l.us < us) {
            self.longest = Some(Longest {
                us,
                short,
                last,
                of,
                program: program(),
            });
        }
    }

    fn told(&self, frames: f64) -> String {
        let ms = |us: u64| us as f64 / 1000.0;
        let each = |us: u64| ms(us) / self.waits.max(1) as f64;
        let mut line = format!(
            "{:.2} submissions a frame waited {:.1} ms or more for noted lists, {:.2} ms a frame. The list made last had \
             been closed {:.2} ms before, stood {:.2} ms in line and took {:.2} ms to make, on average. {} of the {} waits, \
             {:.2} ms of {:.2}, ended with one submission or none left for the graphics queue: it can have stood still for no \
             others",
            self.waits as f64 / frames,
            ms(WORTH_US),
            ms(self.us) / frames,
            each(self.last.closed),
            each(self.last.stood),
            each(self.last.making),
            self.short,
            self.waits,
            ms(self.short_us),
            ms(self.us),
        );
        if let Some(l) = &self.longest {
            line += &format!(
                ". The longest: {:.2} ms, the graphics queue {}, for list {} of {}, closed {:.2} ms before, {:.2} ms in line, \
                 {:.2} ms in the making, its last program {}",
                ms(l.us),
                if l.short {
                    "short of work"
                } else {
                    "with work"
                },
                l.last.at + 1,
                l.of,
                ms(l.last.closed),
                ms(l.last.stood),
                ms(l.last.making),
                l.program,
            );
        }
        line
    }
}

pub(super) fn begun(this: This) {
    if !this.is_null() && on() {
        stream(this).times.begun();
    }
}

/// A submission of `lists` waited since `began` ([`now_us`]). All of them are made.
pub(super) fn submission(began: u64, lists: &[This]) {
    let us = now_us().saturating_sub(began);
    if us < WORTH_US {
        return;
    }
    // (What is not sent yet is work it has.)
    let short = !crate::submitahead::busy()
        && crate::host::host().is_some_and(|h| !crate::host::joins::busy(h));
    let times = lists
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.is_null())
        .map(|(at, &l)| (at, &stream(l).times));
    let Some(last) = last(began, times) else {
        return;
    };
    let program =
        || with_recording(lists[last.at], |_, state| state.last_program()).unwrap_or_default();
    lock(&WAITS)
        .get_or_insert_with(Waits::default)
        .add(us, short, last, lists.len(), program);
}

pub(super) fn line(frames: f64) {
    let waits = lock(&WAITS).take();
    if let Some(waits) = waits {
        tracing::info!("{}", waits.told(frames));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn sleeps(_: This, _: *mut u64) {
        std::thread::sleep(std::time::Duration::from_millis(3));
    }

    fn chunk() -> Vec<u64> {
        let mut words = Vec::new();
        append(&mut words, sleeps, |_| ());
        words
    }

    fn times(t: &Times) -> [u64; 2] {
        [&t.stood, &t.making].map(|t| t.load(Relaxed))
    }

    #[test]
    fn a_list_knows_how_long_it_stood_in_line_and_how_long_its_making_took() {
        let s = Arc::new(Stream::default());
        let from = now_us();
        lock(&s.line).chunks.push_back(chunk());
        s.times.given();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(translate(std::ptr::null(), &s, false));
        let [stood, making] = times(&s.times);
        assert!(stood >= 19_000 && making >= 2_900, "{stood} {making}");
        assert!(stood + making <= now_us() - from);
        assert!(s.times.ended.load(Relaxed) >= from + stood + making);
        // Taken with nothing standing in line, as by the submitting thread: that is making alone.
        lock(&s.line).chunks.extend([chunk(), chunk()]);
        assert!(translate(std::ptr::null(), &s, false));
        let [stood_then, making_then] = times(&s.times);
        assert!(
            stood_then == stood && making_then >= making + 5_900,
            "{stood_then} {making_then}"
        );
        // Nothing to make, nothing noted.
        assert!(!translate(std::ptr::null(), &s, false));
        assert_eq!(times(&s.times), [stood_then, making_then]);
        s.times.begun();
        assert_eq!((times(&s.times), s.times.ended.load(Relaxed)), ([0; 2], 0));
    }

    #[test]
    fn the_list_made_last_is_told_unless_all_were_made_before() {
        let made = |closed: u64, stood: u64, ended: u64| {
            let t = Times::default();
            t.closed.store(closed, Relaxed);
            t.stood.store(stood, Relaxed);
            t.ended.store(ended, Relaxed);
            t
        };
        let lists = [
            made(900, 1, 950),
            made(400, 7, 1600),
            made(980, 3, 1300),
            Times::default(),
        ];
        let of = |began| last(began, lists.iter().enumerate());
        assert_eq!(
            of(1000),
            Some(Last {
                at: 1,
                closed: 600,
                stood: 7,
                making: 0
            })
        );
        assert_eq!(of(1601), None);
    }

    #[test]
    fn waits_are_summed_and_the_longest_is_kept_with_its_list() {
        let mut waits = Waits::default();
        let list = |at, closed, stood, making| Last {
            at,
            closed,
            stood,
            making,
        };
        waits.add(400, false, list(3, 1000, 100, 300), 9, || "aa".into());
        waits.add(2000, true, list(0, 3000, 300, 900), 5, || "bb".into());
        waits.add(600, false, list(1, 200, 200, 0), 7, || {
            unreachable!("not the longest")
        });
        let told = waits.told(2.0);
        for part in [
            "1.50 submissions a frame waited 0.1 ms or more for noted lists, 1.50 ms a frame",
            "closed 1.40 ms before, stood 0.20 ms in line and took 0.40 ms to make",
            "1 of the 3 waits, 2.00 ms of 3.00, ended with one submission or none left for the graphics queue",
            "The longest: 2.00 ms, the graphics queue short of work, for list 1 of 5, closed 3.00 ms before, 0.30 ms in line, \
             0.90 ms in the making, its last program bb",
        ] {
            assert!(told.contains(part), "{part}\n{told}");
        }
    }
}
