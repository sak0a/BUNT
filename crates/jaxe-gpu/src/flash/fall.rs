//! Light that goes at once and comes back slowly.
//!
//! The lags of [`super::flash_poll`] look for a picture that differs from two that are alike, up to 30 frames to
//! each side of it. What the title gathers over many frames, its indirect light and its exposure, can be gone from one
//! frame to the next and need a second to fill again. 30 frames behind such a fall the picture is often still dark:
//! then no lag sees it, and where one does it names a frame on the way back and not the fall.
//!
//! Here the picture has to stand still. Then blocks lose a quarter of their light or more within three frames and
//! next to none gains any. It is told when most of them are back, with what the engine knows of the frames at the fall.
//! A light that stays out, a cut and what moves through the picture are not told. The card copies nothing more for
//! this: these are the block means of the rows that the other lags read.
use super::AGREE;
use std::{collections::VecDeque, time::Duration};

/// Blocks that must fall, of 288: what comes into the picture from a side covers fewer in three frames.
const LEAST: usize = 12;
/// What a block loses, in parts of what it had and at least.
const SHARE: f32 = 0.25;
const DEPTH: f32 = 0.03;
/// A fall takes this many frames at most, and the picture stood still for as many ahead of it.
const AT_ONCE: usize = 3;
/// How many frames a light may take to come back.
const WITHIN: u64 = 240;
/// Frames whose rows were not read (the card was behind) do not end a watch. So many do.
const GAP: u64 = 30;
/// How far back [`Fall::rays_left_out`] counts: dispatches are counted as they are recorded, a few frames ahead of the
/// picture they are missing in.
const RECORDED: usize = 12;
/// Lines of a session.
const LINES: u32 = 24;

struct Seen {
    frame: u64,
    means: Vec<f32>,
    left_out: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fall {
    /// The first dark frame, and how many later most of it was back.
    pub(crate) frame: u64,
    pub(crate) back_after: u64,
    /// Blocks that fell, those that stood as they were, and all.
    pub(crate) blocks: usize,
    pub(crate) steady: usize,
    pub(crate) all: usize,
    /// The mean of those that fell, ahead of it and at its lowest.
    pub(crate) before: f32,
    pub(crate) low: f32,
    /// Ray dispatches the engine left out or gave nothing to hit in the frames around the fall.
    pub(crate) rays_left_out: u64,
}

struct Open {
    fall: Fall,
    fallen: Vec<usize>,
    before: Vec<f32>,
    /// Each block's lowest since.
    low: Vec<f32>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Told {
    /// Just now, at this frame.
    Fell(u64),
    Back(Fall),
}

#[derive(Default)]
pub(crate) struct Detector {
    recent: VecDeque<Seen>,
    open: Option<Open>,
}

fn mean(of: &[f32], blocks: &[usize]) -> f32 {
    blocks.iter().map(|&i| of[i]).sum::<f32>() / blocks.len().max(1) as f32
}

impl Detector {
    /// The block means of `frame`, in order of the frames, and the count of ray dispatches left out so far.
    pub(crate) fn sees(&mut self, frame: u64, means: &[f32], left_out: u64) -> Option<Told> {
        let broken = self.recent.back().is_some_and(|last| {
            last.means.len() != means.len() || frame <= last.frame || frame - last.frame > GAP
        });
        if broken {
            *self = Self::default();
        }
        if self.recent.len() > RECORDED {
            self.recent.pop_front();
        }
        self.recent.push_back(Seen { frame, means: means.to_vec(), left_out });
        if let Some(open) = &mut self.open {
            if frame - open.fall.frame > WITHIN {
                self.open = None;
            } else if open.back(means) {
                let Open { mut fall, .. } = self.open.take()?;
                fall.back_after = frame - fall.frame;
                return Some(Told::Back(fall));
            }
            return None;
        }
        self.open = self.fell();
        self.open.as_ref().map(|open| Told::Fell(open.fall.frame))
    }

    fn fell(&self) -> Option<Open> {
        let n = self.recent.len();
        let [earlier, before] = [2 * AT_ONCE + 1, AT_ONCE + 1].map(|k| n.checked_sub(k));
        let (earlier, before, now) = (&self.recent[earlier?], &self.recent[before?], self.recent.back()?);
        let (mut fallen, mut stood, mut steady, mut risen) = (Vec::new(), 0, 0, 0);
        for (i, ((&a, &b), &c)) in earlier.means.iter().zip(&before.means).zip(&now.means).enumerate() {
            // (False for what is no number.)
            if !((a - b).abs() < AGREE && c.is_finite()) {
                continue;
            }
            stood += 1;
            if b - c >= (b * SHARE).max(DEPTH) {
                fallen.push(i);
            } else if c - b >= AGREE {
                risen += 1;
            } else if b - c < AGREE {
                steady += 1;
            }
        }
        let all = now.means.len();
        if fallen.len() < LEAST || risen * 8 > fallen.len() || stood * 4 < all * 3 {
            return None;
        }
        let (was, is) = (mean(&before.means, &fallen), mean(&now.means, &fallen));
        let frame = self
            .recent
            .iter()
            .skip(n - AT_ONCE)
            .find(|s| mean(&s.means, &fallen) <= (was + is) / 2.0)?
            .frame;
        let fall = Fall {
            frame,
            back_after: 0,
            blocks: fallen.len(),
            steady,
            all,
            before: was,
            low: is,
            rays_left_out: now.left_out - self.recent[0].left_out,
        };
        Some(Open { fall, fallen, before: before.means.clone(), low: now.means.clone() })
    }
}

impl Open {
    /// Whether most of what fell is as it was before.
    fn back(&mut self, now: &[f32]) -> bool {
        for (low, &now) in self.low.iter_mut().zip(now) {
            *low = low.min(now);
        }
        self.fall.low = self.fall.low.min(mean(now, &self.fallen));
        let back = self.fallen.iter().filter(|&&i| {
            (now[i] - self.before[i]).abs() <= ((self.before[i] - self.low[i]) * 0.3).max(AGREE)
        });
        back.count() * 4 >= self.fallen.len() * 3
    }
}

/// A frame's rows, once the world is on the screen.
pub(super) fn watch(detector: &mut Detector, frame: u64, means: &[f32]) {
    use crate::{lighting_probe::around, session::elapsed, shortcuts::{Cut, counted}};
    use std::sync::{OnceLock, atomic::{AtomicU32, AtomicU64, Ordering::Relaxed}};
    static SCENE: OnceLock<Duration> = OnceLock::new();
    static FELL_MS: AtomicU64 = AtomicU64::new(0);
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.load(Relaxed) >= LINES || crate::capture::first_world_frame().is_none() {
        return;
    }
    let scene = *SCENE.get_or_init(elapsed);
    let left_out = [Cut::RaysUnbuilt, Cut::RaysEmpty, Cut::RaysFirst].map(counted).iter().sum();
    match detector.sees(frame, means, left_out) {
        // (A menu or the phone darkens the picture too.)
        Some(Told::Fell(at)) if around(at.saturating_sub(4), frame).ui.is_some() => detector.open = None,
        Some(Told::Fell(at)) => {
            FELL_MS.store((elapsed() - scene).as_millis() as u64, Relaxed);
            crate::screenshot::flash_at(at);
        }
        Some(Told::Back(fall)) => {
            SAID.fetch_add(1, Relaxed);
            tell(&fall, FELL_MS.load(Relaxed), &around(fall.frame.saturating_sub(8), fall.frame + 3));
        }
        None => {}
    }
}

fn tell(fall: &Fall, after_first_scene_ms: u64, around: &crate::lighting_probe::Around) {
    tracing::info!(
        frame = fall.frame,
        after_first_scene_ms,
        back_after_frames = fall.back_after,
        blocks = fall.blocks,
        steady = fall.steady,
        of = fall.all,
        before = fall.before,
        low = fall.low,
        pre_exposure = ?around.pre_exposure,
        reset = ?around.reset,
        rays_left_out = fall.rays_left_out,
        failed = ?around.failed,
        structures = %crate::rt::watch::around(fall.frame.saturating_sub(8), fall.frame + 1),
        "AMD lighting: light went at once and came back"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: usize = 288;

    /// Sun on the lower half, shade above. The blocks of the shade, and a picture of them.
    fn place(shade: f32, sun: f32) -> Vec<f32> {
        (0..ALL).map(|i| if i < ALL / 2 { shade } else { sun }).collect()
    }

    fn told(frames: impl IntoIterator<Item = (u64, Vec<f32>)>) -> Vec<Told> {
        let mut d = Detector::default();
        frames.into_iter().filter_map(|(n, p)| d.sees(n, &p, 0)).collect()
    }

    /// The shade at `frame` when its light goes at 900 and fills again, two thirds of it in 26 frames.
    fn fills(frame: u64) -> f32 {
        match frame.checked_sub(900) {
            Some(dark) => 0.22 - 0.18 * (-(dark as f32) / 24.0).exp(),
            None => 0.22,
        }
    }

    #[test]
    fn light_that_goes_at_once_and_fills_again_is_told_with_its_frame() {
        // (A little grain, and what the sun lights loses some of its light too.)
        let grain = |i: usize, n: u64| ((i as u64 * 7 + n * 13) % 5) as f32 * 0.002;
        let pictures = (0..1200).map(|n| {
            let sun = 0.62 - (0.22 - fills(n)) * 0.2;
            (n, place(fills(n), sun).iter().enumerate().map(|(i, v)| v + grain(i, n)).collect())
        });
        let told = told(pictures);
        let [Told::Fell(900), Told::Back(fall)] = &told[..] else { panic!("{told:?}") };
        assert_eq!((fall.frame, fall.blocks, fall.all), (900, ALL / 2, ALL));
        assert!((15..=40).contains(&fall.back_after), "{fall:?}");
        assert!(fall.low < 0.06 && (fall.before - 0.22).abs() < 0.01, "{fall:?}");
        // No lag of the other watch sees it.
        for lag in [1, 4, 12, 30] {
            for n in 900 - lag..960 {
                let [a, b, c] = [n - lag, n, n + lag].map(|n| place(fills(n), 0.62));
                assert!(crate::flash::swing(&a, &b, &c).is_none(), "lag {lag} at {n}");
            }
        }
    }

    #[test]
    fn a_whole_picture_that_falls_has_no_steady_block() {
        let all = |n: u64| vec![0.5 - (0.22 - fills(n)) * 2.0; ALL];
        let told = told((800..1100).map(|n| (n, all(n))));
        let [Told::Fell(900), Told::Back(fall)] = &told[..] else { panic!("{told:?}") };
        assert_eq!((fall.blocks, fall.steady), (ALL, 0));
    }

    #[test]
    fn frames_that_were_not_read_end_no_watch() {
        let read = |n: &u64| !(899..905).contains(n) && !n.is_multiple_of(7);
        let told = told((800..1100).filter(read).map(|n| (n, place(fills(n), 0.62))));
        let [Told::Fell(905), Told::Back(_)] = &told[..] else { panic!("{told:?}") };
    }

    #[test]
    fn a_light_that_stays_out_is_not_told_and_the_next_fall_is() {
        // Out at 300, and at 900 what is left of it goes and comes back.
        let shade = |n: u64| if n < 300 { 0.5 } else { fills(n) };
        let told = told((200..1200).map(|n| (n, place(shade(n), 0.62))));
        let [Told::Fell(300), Told::Fell(900), Told::Back(fall)] = &told[..] else { panic!("{told:?}") };
        assert_eq!(fall.frame, 900);
    }

    #[test]
    fn a_cut_a_dusk_and_a_car_are_not_told() {
        // To another place and back.
        let other = |n: u64| (400..440).contains(&n);
        assert_eq!(told((300..600).map(|n| (n, if other(n) { place(0.6, 0.1) } else { place(0.2, 0.62) }))), []);
        // The light goes within a second.
        assert_eq!(told((0..300).map(|n| (n, place(0.5 - 0.4 * (n as f32 / 60.0).min(1.0), 0.62)))), []);
        // A dark car, four columns wide and five bands high, drives by: a column in six frames.
        let car = |n: u64| {
            let mut p = place(0.4, 0.62);
            for column in (n / 6).saturating_sub(4)..(n / 6).min(32) {
                for band in 3..8 {
                    p[(band * 32 + column) as usize] = 0.05;
                }
            }
            p
        };
        assert_eq!(told((0..400).map(|n| (n, car(n)))), []);
        assert_eq!(told((0..100).map(|n| (n, vec![f32::NAN; ALL]))), []);
    }

    #[test]
    fn a_moving_view_opens_nothing() {
        let view = |n: u64| (0..ALL as u64).map(|i| ((i * 31 + n * 9) % 97) as f32 / 97.0).collect();
        assert_eq!(told((0..400).map(|n| (n, view(n)))), []);
    }

    #[test]
    fn rays_left_out_shortly_before_the_fall_are_counted_with_it() {
        let mut d = Detector::default();
        let mut fell = Vec::new();
        for n in 800..1000 {
            // Three long ago, two in the frames before.
            let left_out = [810, 820, 830, 896, 897].iter().filter(|&&at| at <= n).count() as u64;
            if let Some(Told::Back(fall)) = d.sees(n, &place(fills(n), 0.62), left_out) {
                fell.push(fall.rays_left_out);
            }
        }
        assert_eq!(fell, [2]);
    }

    #[test]
    fn the_line_says_when_how_much_and_what_was_known() {
        let fall = Fall { frame: 900, back_after: 31, blocks: 144, steady: 120, all: 288, before: 0.25, low: 0.0625, rays_left_out: 2 };
        let around = crate::lighting_probe::Around { pre_exposure: [Some(1.5), Some(1.25)], ..Default::default() };
        let said = crate::shortcuts::tests::said(|| tell(&fall, 15_020, &around));
        assert_eq!(said.len(), 1);
        for part in ["frame=900 after_first_scene_ms=15020 back_after_frames=31 blocks=144 steady=120 of=288",
            "before=0.25 low=0.0625 pre_exposure=[Some(1.5), Some(1.25)] reset=None rays_left_out=2 failed=[]"] {
            assert!(said[0].contains(part), "{}", said[0]);
        }
    }
}
