//! What the samples of a frame and the one before it say: whether the light that other surfaces
//! give fell, where, and what of all it is made from was gone as it did.
//!
//! Ground that sees the sky keeps its light while all around a roof goes dark, so a mean of the whole
//! picture hardly moves. Each picture is judged in [`PARTS`] parts.
use std::collections::BTreeMap;

type Values = BTreeMap<String, f32>;

/// The names of the samples. The pictures are of light packed in three numbers with one power.
pub(crate) const RAYS: &str = "probe_fall_rays_rgb9e5";
pub(crate) const PROBES: &str = "probe_fall_probes_before_rgb9e5";
pub(crate) const GATHERED: &str = "probe_fall_gathered_rgb9e5";
pub(crate) const BEFORE: &str = "probe_fall_before_rgb9e5";
pub(crate) const OUT: &str = "probe_fall_out_rgb9e5";
/// Records, colours and directions of [`RUNS`] runs of [`RUN`] rays.
pub(crate) const HITS: &str = "probe_fall_hits";
/// The numbers of the light cache's lists.
pub(crate) const LISTS: &str = "probe_fall_lists";

/// Parts a row of a picture is judged in, and of a picture.
pub(crate) const COLUMNS: usize = 16;
pub(crate) const PARTS: usize = 4 * COLUMNS;
/// Rays read back: [`RUN`] in a row at [`RUNS`] places. 12 bytes of record each, behind all
/// of them 4 of colour each, and behind these 4 of direction.
pub(crate) const RUNS: usize = 32;
pub(crate) const RUN: usize = 64;
/// The numbers of the two lists of the light cache's shadow rays. Nearly all of them on the second is what
/// [`super::super::guard`] takes for a cache filled anew.
const KNOWN: usize = 15;
const NEW: usize = 16;

/// A value less than this much of the one before has fallen, and the other way round it has risen.
const FALLEN: f32 = 0.6;
/// Light below it is a night, a cellar or a loading screen: nothing there can fall.
const LEAST: f32 = 1e-4;
/// So many parts have to fall at once, and so many times as many as rise, as a moving view has both.
const AT_ONCE: usize = 4;
/// The frames behind a fall whose light is told.
pub(crate) const BEHIND: [u64; 8] = [0, 1, 2, 5, 10, 20, 30, 45];

/// The light of a packed colour.
fn packed(w: u32) -> f32 {
    let m = |shift: u32| (w >> shift & 511) as f32;
    (0.2126 * m(0) + 0.7152 * m(9) + 0.0722 * m(18)) * 2f32.powi((w >> 27) as i32 - 24)
}

/// What is told of the rays, in this order.
pub(crate) const TOLD: [&str; 6] = ["share", "light", "none", "sky", "other", "other_light"];

/// Of the rays read back: how many of those traced hit something, the mean light of those, how many of
/// those brought none, the mean light of the ones that missed, how many were not traced as they had
/// their light from elsewhere, and its mean.
///
/// The trace passes by a ray with one of the two top bits in its direction and leaves its record as it
/// was. With the topmost the ray counts for nothing.
pub(crate) fn rays(bytes: &[u8]) -> Option<[f32; 6]> {
    const ALL: usize = RUNS * RUN;
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let (mut hit, mut missed, mut other, mut none) = ((0u32, 0.0), (0u32, 0.0), (0u32, 0.0), 0u32);
    for run in 0..RUNS {
        let way = |n: usize| word(ALL * 16 + 4 * (RUN * run + n));
        let first = way(0)?;
        // A place behind the last probe holds no directions.
        if (1..RUN).all(|n| way(n) == Some(first)) {
            continue;
        }
        for n in 0..RUN {
            let (way, n) = (way(n)?, RUN * run + n);
            let of = packed(word(ALL * 12 + 4 * n)?);
            let to = match way >> 30 {
                0 if word(12 * n + 8)? >> 31 != 0 => {
                    none += u32::from(of == 0.0);
                    &mut hit
                }
                0 => &mut missed,
                1 => &mut other,
                _ => continue,
            };
            to.0 += 1;
            to.1 += of;
        }
    }
    let per = |a: f32, n: u32| a / n.max(1) as f32;
    let traced = hit.0 + missed.0;
    (traced + other.0 > 0).then(|| {
        [
            per(hit.0 as f32, traced),
            per(hit.1, hit.0),
            per(none as f32, hit.0),
            per(missed.1, missed.0),
            per(other.0 as f32, traced + other.0),
            per(other.1, other.0),
        ]
    })
}

/// The key of a part's mean.
pub(crate) fn part(key: &str, n: usize) -> String {
    format!("{key}_part{n}")
}

fn parts(of: &Values, key: &str) -> Vec<Option<f32>> {
    (0..PARTS).map(|n| of.get(&part(key, n)).copied()).collect()
}

/// A number of the small buffers the step over time takes: of entry `entry`, by what it ends with.
fn number(of: &Values, entry: &str, ends: &str) -> Option<f32> {
    let begins = format!("probe_temporal_{}_{entry}_", super::super::guard::TEMPORAL);
    of.range(begins.clone()..)
        .take_while(|(key, _)| key.starts_with(&begins))
        .find(|(key, _)| key.ends_with(ends))
        .map(|(_, &value)| value)
}

/// What a stored value is to be multiplied by, of this frame (`t0+23`) or the one before
/// (`t0+38`). `Some(0.0)` where the buffer holds no number above 0.
fn exposure(of: &Values, entry: &str) -> Option<f32> {
    number(of, entry, "_exposure_in_scale")
        .or_else(|| number(of, entry, "_exposure_in_invalid").map(|_| 0.0))
}

/// By how much the exposure the light is stored at changed.
fn by(was: &Values, now: &Values) -> f32 {
    match [now, was].map(|of| exposure(of, "t0+23").filter(|&by| by > 0.0)) {
        [Some(now), Some(was)] => now / was,
        _ => 1.0,
    }
}

/// The parts of picture `key` that fell, and how many rose.
fn changes(was: &Values, now: &Values, key: &str) -> (Vec<usize>, usize) {
    let by = by(was, now);
    let (mut fell, mut rose) = (Vec::new(), 0);
    for (n, pair) in parts(was, key).into_iter().zip(parts(now, key)).enumerate() {
        if let (Some(a), Some(b)) = pair {
            if a > LEAST && b * by < FALLEN * a {
                fell.push(n);
            }
            rose += usize::from(b * by > LEAST && a < FALLEN * b * by);
        }
    }
    (fell, rose)
}

/// The parts of the picture whose light fell from one frame to the next, if it fell.
pub(crate) fn fell(was: &Values, now: &Values) -> Option<Vec<usize>> {
    let (fell, rose) = changes(was, now, OUT);
    (fell.len() >= AT_ONCE && fell.len() >= AT_ONCE * rose).then_some(fell)
}

/// The light of picture `key` in the parts `of`.
fn light(values: &Values, key: &str, of: &[usize]) -> Option<f32> {
    of.iter().map(|&n| values.get(&part(key, n)).copied()).sum()
}

fn less(now: Option<f32>, was: Option<f32>) -> bool {
    matches!((now, was), (Some(now), Some(was)) if was > 0.0 && now < FALLEN * was)
}

/// Why, as far as the samples tell. The nearest cause first: what stands further up makes what is
/// below it dark as well.
pub(crate) fn cause(was: &Values, now: &Values, fallen: &[usize]) -> &'static str {
    let get = |of: &Values, key: &str| of.get(key).copied();
    let asked = |of: &Values| number(of, "t1+28", "_constants_in_reproject");
    let gone = |entry| exposure(now, entry) == Some(0.0);
    let there = |of: &Values, key| light(of, key, fallen);
    let list = |of: &Values, n: usize| get(of, &format!("{LISTS}_{n}"));
    let hits = |of: &Values, what: &str| get(of, &format!("{HITS}_{what}"));
    let anew = matches!((list(was, KNOWN), list(now, KNOWN), list(now, NEW)),
        (Some(was), Some(known), Some(new)) if was > 0.0 && known < was / 4.0 && new > 4.0 * known.max(1.0));
    if gone("t0+23") {
        "this frame's exposure is 0 or no number"
    } else if gone("t0+38") {
        "the exposure of the frame before is 0 or no number"
    } else if less(there(now, BEFORE), there(was, BEFORE)) && less(there(now, BEFORE), there(was, OUT)) {
        "the light of the frame before was lost between the two frames"
    } else if anew {
        "nearly all shadow rays of the light cache went to its second list, as when it is filled anew"
    } else if less(hits(now, "share"), hits(was, "share")) {
        "fewer rays hit anything: something is missing from what they run through"
    } else if less(hits(now, "light"), hits(was, "light")) {
        "what the rays hit brought less light, as many of them hit something"
    } else if less(hits(now, "other_light"), hits(was, "other_light")) {
        "the light of the rays that are not traced fell"
    } else if changes(was, now, PROBES).0.len() >= AT_ONCE {
        "the probes' light of the frame before was lost"
    } else if less(there(now, GATHERED), there(was, GATHERED)) {
        "the gathered light fell, what the rays brought did not"
    } else if asked(was).is_some_and(|a| a != 0.0) && asked(now) == Some(0.0) {
        "the title asked for no frame before"
    } else if [BEFORE, GATHERED].iter().any(|key| there(now, key).is_none()) || hits(now, "light").is_none() {
        "not all of it was sampled"
    } else {
        "nothing it is made from fell: a view it is read through, or the program"
    }
}

/// The light of the parts that fell in the frames [`BEHIND`] the fall, in hundredths of what it was.
pub(crate) fn curve<'a>(was: &Values, fallen: &[usize], at: impl Fn(u64) -> Option<&'a Values>) -> Vec<(u64, f32)> {
    let Some(before) = light(was, OUT, fallen).filter(|&l| l > 0.0) else { return Vec::new() };
    BEHIND
        .iter()
        .filter_map(|&n| {
            let now = at(n)?;
            Some((n, (100.0 * by(was, now) * light(now, OUT, fallen)? / before).round()))
        })
        .collect()
}

/// What the rays brought in the frame before a fall (-1) and in those [`BEHIND`] it, as [`TOLD`] has it.
pub(crate) fn hits<'a>(at: impl Fn(i64) -> Option<&'a Values>) -> Vec<(i64, [f32; 6])> {
    let of = |n: i64| {
        let values = at(n)?;
        let mut all = [0.0; 6];
        for (to, what) in all.iter_mut().zip(TOLD) {
            *to = *values.get(&format!("{HITS}_{what}"))?;
        }
        Some((n, all))
    };
    std::iter::once(-1).chain(BEHIND.map(|n| n as i64)).filter_map(of).collect()
}

/// The numbers of the light cache's lists.
pub(crate) fn lists(of: &Values) -> Vec<u32> {
    (0..22).map_while(|n| of.get(&format!("{LISTS}_{n}")).map(|&v| v as u32)).collect()
}

/// Each picture's light in the parts that fell, as it was and as it is, and the small numbers.
pub(crate) fn steps(was: &Values, now: &Values, fallen: &[usize]) -> Vec<(&'static str, Option<f32>, Option<f32>)> {
    let n = fallen.len().max(1) as f32;
    let mean = |of: &Values, key| light(of, key, fallen).map(|l| l / n);
    let get = |of: &Values, key: &str| of.get(key).copied();
    let mut all = vec![
        ("rays, all", get(was, RAYS), get(now, RAYS)),
        ("probes before, all", get(was, PROBES), get(now, PROBES)),
        ("gathered", mean(was, GATHERED), mean(now, GATHERED)),
        ("before", mean(was, BEFORE), mean(now, BEFORE)),
        ("out", mean(was, OUT), mean(now, OUT)),
    ];
    for (name, entry) in [("exposure", "t0+23"), ("exposure before", "t0+38")] {
        all.push((name, exposure(was, entry), exposure(now, entry)));
    }
    let asked = |of: &Values| number(of, "t1+28", "_constants_in_reproject");
    all.push(("asks for the frame before", asked(was), asked(now)));
    all
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const EXPOSURE: &str = "probe_temporal_34fb51b8a0312e82_t0+23_buf7_off0_len16_exposure_in";
    const EXPOSURE_BEFORE: &str = "probe_temporal_34fb51b8a0312e82_t0+38_buf9_off16_len16_exposure_in";
    const CONSTANTS: &str = "probe_temporal_34fb51b8a0312e82_t1+28_buf3_off512_len560_constants_in";
    /// The parts under the roof: the upper half.
    const ROOF: std::ops::Range<usize> = 0..PARTS / 2;

    /// Sets picture `key` to `roof` under the roof and to `open` where the sky is seen.
    pub(crate) fn put(of: &mut Values, key: &str, roof: f32, open: f32) {
        for n in 0..PARTS {
            of.insert(part(key, n), if ROOF.contains(&n) { roof } else { open });
        }
        of.insert(key.to_owned(), (roof + open) / 2.0);
    }

    /// A frame as the sampler leaves it: 0.1 under the roof and 0.9 outside, all in order.
    pub(crate) fn frame() -> Values {
        let mut of = Values::new();
        for key in [RAYS, PROBES, GATHERED, BEFORE, OUT] {
            put(&mut of, key, 0.1, 0.9);
        }
        for (key, v) in TOLD.into_iter().zip([0.7, 0.4, 0.01, 1.2, 0.3, 0.5]) {
            of.insert(format!("{HITS}_{key}"), v);
        }
        for n in 0..22 {
            of.insert(format!("{LISTS}_{n}"), if n == KNOWN { 9_000.0 } else { 40.0 });
        }
        of.insert(format!("{EXPOSURE}_scale"), 2.0);
        of.insert(format!("{EXPOSURE}_inverse"), 0.5);
        of.insert(format!("{EXPOSURE_BEFORE}_scale"), 2.0);
        of.insert(format!("{CONSTANTS}_reproject"), 1.0);
        of
    }

    /// The same with the picture under the roof at `out`, and `change`.
    fn dark(out: f32, change: impl FnOnce(&mut Values)) -> Values {
        let mut of = frame();
        put(&mut of, OUT, out, 0.9);
        change(&mut of);
        of
    }

    #[test]
    fn a_roof_that_goes_dark_is_told_though_the_picture_as_a_whole_keeps_its_light() {
        let now = dark(0.01, |_| ());
        // (91 % of the whole picture's light is there.)
        assert!(now[OUT] / frame()[OUT] > 0.9);
        assert_eq!(fell(&frame(), &now), Some(ROOF.collect()));
        assert_eq!(fell(&frame(), &frame()), None);
        assert_eq!(fell(&frame(), &dark(0.062, |_| ())), None, "62 %");
        assert!(fell(&frame(), &dark(0.058, |_| ())).is_some(), "58 %");
        // Half of it stored, at twice the exposure: the same light.
        let twice = dark(0.05, |of| {
            put(of, OUT, 0.05, 0.45);
            of.insert(format!("{EXPOSURE}_scale"), 4.0);
        });
        assert_eq!(fell(&frame(), &twice), None);
        // The night, and a frame without a sample.
        let night = |out| dark(out, |of| put(of, OUT, out, out));
        assert_eq!(fell(&night(2e-5), &night(0.0)), None);
        assert_eq!((fell(&frame(), &Values::new()), fell(&Values::new(), &frame())), (None, None));
    }

    #[test]
    fn a_moving_view_and_a_single_dark_part_are_no_fall() {
        let turned = dark(0.1, |of| {
            for n in 0..PARTS {
                of.insert(part(OUT, n), if n % 2 == 0 { 0.02 } else { 0.9 });
            }
        });
        assert_eq!(fell(&frame(), &turned), None);
        let few = |count| dark(0.1, |of| (0..count).for_each(|n| { of.insert(part(OUT, n), 0.01); }));
        assert_eq!((fell(&frame(), &few(3)), fell(&frame(), &few(4))), (None, Some(vec![0, 1, 2, 3])));
    }

    #[test]
    fn each_cause_is_named_by_what_was_gone() {
        let why = |change: &dyn Fn(&mut Values)| {
            let now = dark(0.01, change);
            cause(&frame(), &now, &fell(&frame(), &now).unwrap())
        };
        let hits = |key: &'static str, v: f32| move |of: &mut Values| { of.insert(format!("{HITS}_{key}"), v); };
        assert!(why(&|_| ()).starts_with("nothing it is made from fell"));
        assert!(why(&|of| put(of, BEFORE, 0.0, 0.9)).starts_with("the light of the frame before was lost"));
        assert!(why(&|of| put(of, PROBES, 0.0, 0.9)).starts_with("the probes' light of the frame before"));
        assert!(why(&|of| put(of, GATHERED, 0.0, 0.9)).starts_with("the gathered light fell"));
        assert!(why(&hits("light", 0.02)).starts_with("what the rays hit brought less light"));
        // The ground is gone: fewer hits, and what hits brings as much as before.
        assert!(why(&hits("share", 0.2)).starts_with("fewer rays hit anything"));
        assert!(why(&hits("other_light", 0.0)).starts_with("the light of the rays that are not traced"));
        // All cells on the list of new ones. The same lists while a few are new: no.
        let list = |known: f32, new: f32| move |of: &mut Values| {
            of.insert(format!("{LISTS}_{KNOWN}"), known);
            of.insert(format!("{LISTS}_{NEW}"), new);
            hits("light", 0.02)(of);
        };
        assert!(why(&list(100.0, 9_000.0)).starts_with("nearly all shadow rays of the light cache"));
        for (known, new) in [(8_000.0, 1_000.0), (8_000.0, 40_000.0), (100.0, 100.0)] {
            assert!(why(&list(known, new)).starts_with("what the rays hit brought less light"), "{known} {new}");
        }
        assert!(why(&|of| { of.insert(format!("{CONSTANTS}_reproject"), 0.0); }).starts_with("the title asked for no frame"));
        for (buffer, says) in [(EXPOSURE, "this frame's"), (EXPOSURE_BEFORE, "the exposure of the frame before")] {
            let why = why(&|of| {
                of.insert(format!("{buffer}_invalid"), 1.0);
                of.remove(&format!("{buffer}_scale"));
            });
            assert!(why.starts_with(says), "{why}");
        }
        assert_eq!(why(&|of| { of.remove(&part(GATHERED, 0)); }), "not all of it was sampled");
        assert_eq!(why(&|of| { of.remove(&format!("{HITS}_light")); }), "not all of it was sampled");
    }

    /// The light of the frame before is dark in the frames behind a fall too, as it is what the
    /// fall left. That is no loss of its own.
    #[test]
    fn what_a_fall_leaves_is_not_taken_for_another_loss() {
        let first = dark(0.05, |_| ());
        let second = dark(0.02, |of| put(of, BEFORE, 0.05, 0.9));
        let parts = fell(&first, &second).unwrap();
        assert!(cause(&first, &second, &parts).starts_with("nothing it is made from fell"));
    }

    #[test]
    fn the_curve_is_of_the_parts_that_fell() {
        let of: Vec<Values> = (0..46).map(|n| dark(0.1 * (1.0 - 0.9f32.powi(n + 1)), |_| ())).collect();
        let parts = fell(&frame(), &of[0]).unwrap();
        let whole = curve(&frame(), &parts, |n| of.get(n as usize));
        assert_eq!(whole.iter().map(|p| p.0).collect::<Vec<_>>(), BEHIND);
        assert_eq!((whole[0].1, whole[1].1, whole[7].1), (10.0, 19.0, 99.0));
        assert_eq!(curve(&frame(), &parts, |n| of.get(n as usize).filter(|_| n < 3)).len(), 3);
        assert_eq!(steps(&frame(), &of[0], &parts).len(), 8);
        let was = frame();
        let hits = hits(|n| if n < 0 { Some(&was) } else { of.get(n as usize).filter(|_| n < 2) });
        assert_eq!(hits, [-1, 0, 1].map(|n| (n, [0.7, 0.4, 0.01, 1.2, 0.3, 0.5])));
        assert_eq!(lists(&was)[KNOWN], 9_000);
    }

    #[test]
    fn rays_are_counted_by_what_their_records_say() {
        const ALL: usize = RUNS * RUN;
        let mut bytes = vec![0u8; ALL * 20];
        let mut put = |at: usize, w: u32| bytes[at..at + 4].copy_from_slice(&w.to_le_bytes());
        let light = |times: u32| (23 + times) << 27 | 1 << 9; // 0.7152, twice that, ...
        // Half the places lie behind the last probe and hold what an earlier picture left.
        for n in 0..ALL / 2 {
            // Of eight rays: two hit, one of them brings nothing; one misses; four are not traced, and
            // their records are old ones of hits; one counts for nothing and would be bright.
            let (way, hit, colour) = match n % 8 {
                0 => (n as u32, true, light(1)),
                1 => (n as u32, true, 0),
                2 => (n as u32, false, light(2)),
                3..7 => (1 << 30 | n as u32, true, light(3)),
                _ => (1 << 31 | n as u32, true, light(8)),
            };
            // (Bit 30: the side of the triangle.)
            put(12 * n + 8, u32::from(hit) << 31 | 1 << 30 | 5);
            put(ALL * 12 + 4 * n, colour);
            put(ALL * 16 + 4 * n, way);
        }
        for n in ALL / 2..ALL {
            put(12 * n + 8, 1 << 31);
            put(ALL * 12 + 4 * n, light(8));
        }
        let all = rays(&bytes).unwrap().map(|v| (v * 1e4).round());
        assert_eq!(all, [2.0 / 3.0, 0.3576, 0.5, 1.4304, 4.0 / 7.0, 2.8608].map(|v: f32| (v * 1e4).round()));
        assert!(rays(&bytes[..bytes.len() - 4]).is_none());
        assert!(rays(&vec![0; ALL * 20]).is_none());
    }
}
