//! `JAXE_LIGHTING_FALL=1`: what was gone of all that the light of other surfaces is made from, in the
//! frame it went dark.
//!
//! The watch over the picture (`crate::flash`'s `fall`) says when light goes at once and comes back. It
//! cannot say why, and `JAXE_PROBE_CHAIN`, which names every step of that light, reads back far too much to
//! stay on.
//!
//! Here the light itself is asked at five programs a frame, five pictures and some small buffers:
//! - where the light of the probes' rays is spread into the probes ([`INJECT`]), of 2,048 rays all over
//!   the picture whether they hit something, and what each brought. Which of them were traced stands in their
//!   directions, which the trace ([`TRACE`]) shows;
//! - behind the last of the programs that plan the light cache's work ([`PLAN`]), how long its lists are;
//! - ahead of the filter of the probes' light ([`FILTER`]), what their rays brought and the probes' light
//!   of the frame before;
//! - around the last step over time ([`super::guard::TEMPORAL`]), the gathered light, the light of the
//!   frame before, both exposures, whether the title asks for the frame before, and what comes out.
//!
//! Of each picture four rows, in sixteen parts each. A fall is light that goes in some parts at once and
//! rises in next to none, so ground that sees the sky does not hide it. It is said once its curve is
//! whole, 45 frames later. A cut of the title's falls too and is said as well. Nothing is read back where
//! `JAXE_LIGHTING_PROBES` is on, which reads the same pictures under other names.
use super::*;

pub(super) mod judge;

const FILTER: &str = "8cb27ccf2d50c606";
const INJECT: &str = "6bb493a39685ddcc";
const TRACE: &str = "f22a76fcb967ee59";
const PLAN: &str = "29cb081b31c4db70";
/// The bytes of the light cache's numbers.
const NUMBERS: u64 = 88;
/// As long as the full monitor waits for what was read back.
const LATE: u64 = 18;
/// The most falls said in a run.
const MOST: u64 = 64;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::flash::monitor()
        && *ON.get_or_init(|| {
            let on = std::env::var("JAXE_LIGHTING_FALL").as_deref().map(str::trim) == Ok("1") && !enabled();
            if on {
                tracing::info!("AMD lighting: falls of the light of other surfaces are looked for (JAXE_LIGHTING_FALL)");
            }
            on
        })
}

/// The entries of the table at root parameter `slot` that the program `hash` takes it from.
pub(crate) fn entries(hash: &str, slot: u8) -> &'static [u32] {
    if !on() {
        return &[];
    }
    match (hash, slot) {
        (FILTER, 1) => &[7, 8],
        (TRACE, 0) => &[7],
        (INJECT, 1) => &[3, 4],
        (PLAN, 1) => &[8],
        (guard::TEMPORAL, 0) => &[23, 38],
        (guard::TEMPORAL, 1) => &[9, 15, 22, 23, 28],
        _ => &[],
    }
}

pub(super) fn takes(hash: &str) -> bool {
    matches!(hash, FILTER | INJECT | PLAN | TRACE | guard::TEMPORAL) && on()
}

/// The picture of a view of table 1 that can be copied now, with its state and the level it shows.
fn picture(list: &HostList, views: &[Named], entry: u32) -> Option<(Arc<crate::resource::HostTexture>, u32, u32)> {
    let named = views.iter().find(|n| (n.slot, n.entry) == (1, entry))?;
    let placed = crate::descriptor::host::placed_texture(&named.view);
    let (r, out, desc) = match placed.as_ref().unwrap_or(&named.view) {
        View::Unordered(r, _, desc) => (*r, true, desc),
        View::Shader(r, desc) => (*r, false, desc),
        _ => return None,
    };
    let r = r as crate::object::This;
    if crate::resource::buffer_bytes(r).is_some() {
        return None;
    }
    let texture = crate::resource::host_copy_made(r)?;
    let state = list.last_use(&texture)?;
    if if out { state != 8 } else { !readable(state) } || state == 224 && list.kind != crate::allocators::DIRECT {
        return None;
    }
    Some((texture, state, chain::view_mip(desc.as_ref(), out)))
}

/// The bytes a buffer view shows, in the card's buffer they lie in, `least` of them or more.
fn bytes(views: &[Named], (slot, entry): (u8, u32), least: u64) -> Option<(ID3D12Resource, u64, u64)> {
    let named = views.iter().find(|n| (n.slot, n.entry) == (slot, entry))?;
    let (shadow, address, len) = crate::descriptor::host::buffer_copy(&named.view)?;
    shadow.offset_in(address)?;
    // SAFETY: a live buffer, held by its copy.
    let (base, width) = unsafe { (shadow.buffer.GetGPUVirtualAddress(), shadow.buffer.GetDesc().Width) };
    let at = shadow.gpu(address).checked_sub(base)?;
    let len = len.min(shadow.left(address)).min(width.saturating_sub(at));
    (len >= least).then(|| (shadow.buffer.clone(), at, len))
}

/// The directions of the probes' rays as the last trace read them. Where [`INJECT`] has them in its tables
/// is not known, and it reads the same ones.
static WAYS: Mutex<Option<(ID3D12Resource, u64, u64)>> = Mutex::new(None);

/// Reads back the records, colours and directions of [`judge::RUNS`] runs of rays, evenly over all probes.
fn rays(list: &HostList, views: &[Named]) -> bool {
    use judge::{RUN, RUNS};
    let (run, runs) = (RUN as u64, RUNS as u64);
    let of = |at, each| bytes(views, at, each * run * runs);
    let (Some(records), Some(colours), Some(ways)) = (of((1, 3), 12), of((1, 4), 4), lock(&WAYS).clone()) else {
        return false;
    };
    let all = (records.2 / 12).min(colours.2 / 4).min(ways.2 / 4);
    let Some(buffer) = acquire() else { return false };
    crate::barriers::wait(list, crate::barriers::Wait::CopyBefore);
    for ((source, at, _), each, behind) in [(&records, 12, 0), (&colours, 4, 12 * run * runs), (&ways, 4, 16 * run * runs)] {
        list.keep(source);
        for n in 0..runs {
            // (Whole halves of a probe's 128 rays.)
            let from = (all / runs * n).next_multiple_of(run).min(all - run) * each;
            // SAFETY: the buffers live until the list is reset. Each run ends within the view and its place.
            unsafe {
                list.list.CopyBufferRegion(&buffer, behind + n * run * each, source, at + from, run * each);
            }
        }
    }
    crate::barriers::wait(list, crate::barriers::Wait::CopyAfter);
    list.lighting_probe(Probe(Some(Sample {
        region: None,
        buffer,
        frame: 0,
        name: judge::HITS.to_owned(),
        format: 0,
        width: RUNS * RUN * 5,
        rows: 1,
        depth: 1,
        bpp: 4,
        motion: None,
    })));
    true
}

/// What the samples of the rays and of the lists say, as values of their frame.
pub(super) fn metrics(name: &str, bytes: &[u8], extra: &mut BTreeMap<String, f32>) {
    if name == judge::HITS {
        for (what, v) in judge::TOLD.into_iter().zip(judge::rays(bytes).into_iter().flatten()) {
            extra.insert(format!("{name}_{what}"), v);
        }
    } else if name == judge::LISTS {
        for (n, w) in bytes.chunks_exact(4).enumerate() {
            extra.insert(format!("{name}_{n}"), u32::from_le_bytes(w.try_into().unwrap()) as f32);
        }
    }
}

/// The means of a row's parts, of the values read at sixteen places of each.
pub(super) fn row(name: &str, n: usize, of: impl Fn(usize) -> f32, width: usize, extra: &mut BTreeMap<String, f32>) {
    if ![judge::OUT, judge::BEFORE, judge::GATHERED, judge::PROBES].contains(&name) {
        return;
    }
    for column in 0..judge::COLUMNS {
        let values = (0..16).map(|k| of((2 * (16 * column + k) + 1) * width / (32 * judge::COLUMNS)));
        if let Some(v) = mean(values) {
            extra.insert(judge::part(name, n * judge::COLUMNS + column), v);
        }
    }
}

/// Reads back what the dispatch of `hash` takes; what it gives comes behind it.
pub(super) fn before(list: &HostList, hash: &str, views: &[Named]) -> Option<Targets> {
    let take = |entry: u32, name: &str| {
        let taken = picture(list, views, entry).and_then(|(texture, state, mip)| {
            capture(list, &texture.texture, name.to_owned(), state, [u32::MAX; 2], None, mip).then_some(texture)
        });
        if taken.is_none() {
            chain::rejected(hash, "a picture of the fall's watch");
        }
        taken
    };
    if hash == TRACE {
        *lock(&WAYS) = bytes(views, (0, 7), 4 * (judge::RUN * judge::RUNS) as u64);
        return None;
    }
    if hash == INJECT {
        if !rays(list, views) {
            chain::rejected(hash, "the rays of the fall's watch");
        }
        return None;
    }
    if hash == PLAN {
        let Some((source, offset, _)) = bytes(views, (1, 8), NUMBERS) else {
            chain::rejected(hash, "the lists of the fall's watch");
            return None;
        };
        let numbers = chain::Buffer { source, offset, bytes: NUMBERS, stride: 4, key: judge::LISTS.to_owned() };
        return Some(Targets(Vec::new(), vec![numbers], None, None));
    }
    if hash == FILTER {
        take(8, judge::RAYS);
        take(7, judge::PROBES);
        return None;
    }
    take(15, judge::GATHERED);
    let was = take(9, judge::BEFORE);
    let buffers = chain::buffers(list, hash, Some("probe_temporal"), views, chain::dispatch_id());
    // The title has two views to write through and writes one. It is of a picture like the last frame's.
    let like = |texture: &crate::resource::HostTexture| {
        // SAFETY: a live texture, held by its host copy.
        let d = unsafe { texture.texture.GetDesc() };
        (d.Width, d.Height, d.Format.0)
    };
    let out = [23, 22]
        .into_iter()
        .filter_map(|entry| picture(list, views, entry))
        .find(|(texture, ..)| was.as_ref().is_none_or(|was| like(was) == like(texture)));
    let outputs = match out {
        Some((texture, _, mip)) => vec![(texture, judge::OUT.to_owned(), mip)],
        None => {
            chain::rejected(hash, "the picture the fall's watch is for");
            Vec::new()
        }
    };
    Some(Targets(outputs, buffers, None, None))
}

/// Falls seen whose curve is not whole yet, and the last frame looked at.
#[derive(Default)]
struct Seen {
    falls: Vec<(u64, Vec<usize>)>,
    through: u64,
    said: u64,
}
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

pub(super) fn inspect(h: &History, now: u64) {
    look(lock(&SEEN).get_or_insert_with(Seen::default), h, now);
}

fn look(seen: &mut Seen, h: &History, now: u64) {
    let end = now.saturating_sub(LATE);
    let values = |frame: u64| h.frames.get(&frame).map(|row| &row.values);
    for frame in (seen.through + 1).max(end.saturating_sub(100))..=end {
        if let (Some(was), Some(now)) = (values(frame - 1), values(frame))
            && let Some(parts) = judge::fell(was, now)
        {
            seen.falls.push((frame, parts));
        }
    }
    seen.through = seen.through.max(end);
    let whole = judge::BEHIND[judge::BEHIND.len() - 1];
    while seen.falls.first().is_some_and(|(frame, _)| end >= frame + whole) {
        let (frame, parts) = seen.falls.remove(0);
        let (Some(was), Some(row)) = (values(frame - 1), h.frames.get(&frame)) else { continue };
        seen.said += 1;
        if seen.said > MOST {
            continue;
        }
        tracing::warn!(
            frame,
            parts = parts.len(),
            of = judge::PARTS,
            cause = judge::cause(was, &row.values, &parts),
            curve = ?judge::curve(was, &parts, |n| values(frame + n)),
            rays = ?judge::hits(|n| values(frame.checked_add_signed(n)?)),
            steps = ?judge::steps(was, &row.values, &parts),
            lists = ?[judge::lists(was), judge::lists(&row.values)],
            fsr_reset = row.reset,
            ui = ?row.ui,
            left_out = ?row.failed,
            "AMD lighting: the light of other surfaces fell in one frame (curve: frames behind it, hundredths of what it was; \
             rays: frames behind it, share that hit, their light, share of them without any, light of those that missed, \
             share not traced, their light)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::tests::said;

    /// `roof` is the light under a roof in each frame, from frame 1 on; the frame behind it takes that.
    fn frames(roof: impl Iterator<Item = f32>) -> History {
        let mut h = History::default();
        let mut before = 0.1;
        for (n, out) in (1..).zip(roof) {
            let mut values = judge::tests::frame();
            judge::tests::put(&mut values, judge::BEFORE, before, 0.9);
            judge::tests::put(&mut values, judge::OUT, out, 0.9);
            h.frames.entry(n).or_default().values = values;
            before = out;
        }
        h
    }

    /// Looks as the monitor does, at each present.
    fn lines(h: &History, through: u64) -> Vec<String> {
        let mut seen = Seen::default();
        said(|| (1..=through).for_each(|now| look(&mut seen, h, now)))
    }

    #[test]
    fn a_light_that_falls_at_once_and_comes_back_slowly_is_said_once_with_its_curve() {
        // The step over time read its last light as 0 in frame 100 and keeps 15 of it.
        let out = |n: i32| if n < 100 { 0.1 } else { 0.1 * (1.0 - (14.0f32 / 15.0).powi(n - 99)) };
        let h = frames((1..=150).map(out));
        assert!(lines(&h, 100 + 45 + 17).is_empty(), "its curve is not whole");
        let said = lines(&h, 100 + 45 + 40);
        assert_eq!(said.len(), 1, "{said:?}");
        for part in ["frame=100 parts=32 of=64 ", "nothing it is made from fell", "(0, 7.0)", "(10, 53.0)", "(45, 96.0)",
            "(-1, [0.7, 0.4, 0.01, 1.2, 0.3, 0.5])"] {
            assert!(said[0].contains(part), "{part}: {}", said[0]);
        }
        // Dimmer bit by bit to the same depth, and a light that stays: nothing.
        assert!(lines(&frames((1..=150).map(|n| 0.1 * 0.97f32.powi(n))), 190).is_empty());
        assert!(lines(&frames((1..=150).map(|_| 0.1)), 190).is_empty());
    }

    #[test]
    fn a_row_has_the_mean_of_each_sixteenth() {
        let mut extra = BTreeMap::new();
        row(judge::OUT, 2, |x| (x / 160) as f32, 2_560, &mut extra);
        assert_eq!(extra.len(), judge::COLUMNS);
        assert!((0..16).all(|k| extra[&judge::part(judge::OUT, 32 + k)] == k as f32), "{extra:?}");
        // The rays' light is judged by the rays themselves.
        row(judge::RAYS, 0, |_| 1.0, 2_048, &mut extra);
        assert_eq!(extra.len(), judge::COLUMNS);
    }

    #[test]
    fn nothing_is_taken_unless_asked() {
        if std::env::var_os("JAXE_LIGHTING_FALL").is_none() {
            assert!(![guard::TEMPORAL, FILTER, INJECT, PLAN, TRACE].into_iter().any(takes));
            assert!(entries(guard::TEMPORAL, 1).is_empty());
        }
    }
}
