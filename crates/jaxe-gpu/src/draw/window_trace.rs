//! `JAXE_WINDOW_TRACE=1`: where the foreign number of a distant window draw comes from. Off unless
//! asked for, and only with `JAXE_WINDOW_GUARD`, which finds such a draw.
//!
//! The title's own memory had a good record each time it was looked at, thirty indices and no
//! window, and the card read geometry. So for each of these draws it is kept what stood in the
//! title's memory when the draw was recorded and when its list was submitted, what our copy held
//! then as far as the processor can see it, which copy of ours it was, and whether shaders were
//! declared to write there. The same is kept of the record the last culling was given. When the
//! card leaves a draw out it writes down the draw's number, and the log has all of it: whether the
//! title's record never reached the copy, or the copy is another one than the culling wrote, or
//! both were good and somebody wrote between. And each record that is not on the card when its list
//! goes out is told at once, drawn or not.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::host::HostList;
use crate::shadow::Shadow;

pub(super) type Words = [u32; 5];
/// Draws and cullings kept.
const KEPT: usize = 2048;
/// Draws left out that the card writes down.
pub(super) const TOLD: usize = 32;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("JAXE_WINDOW_TRACE").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("distant windows: where a foreign number comes from is kept (JAXE_WINDOW_TRACE)");
        }
        on
    })
}

/// What is known of a record given to the card.
#[derive(Clone, Debug, Default)]
struct Given {
    number: u32,
    frame: u64,
    address: u64,
    /// Our copy: its number, and what kind it is.
    copy: u64,
    kind: &'static str,
    /// Shaders were declared to write in the copy and have not landed; they write these very bytes.
    pending: bool,
    in_flight: bool,
    title_recorded: Option<Words>,
    title_submitted: Option<Words>,
    copy_submitted: Option<Words>,
}

#[derive(Default)]
struct Kept {
    draws: VecDeque<Given>,
    cullings: VecDeque<Given>,
}

static KEPT_NOW: Mutex<Kept> = Mutex::new(Kept { draws: VecDeque::new(), cullings: VecDeque::new() });

fn kept() -> MutexGuard<'static, Kept> {
    KEPT_NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

fn words(read: impl FnOnce(&mut [u8]) -> bool) -> Option<Words> {
    let mut bytes = [0u8; 20];
    read(&mut bytes).then(|| std::array::from_fn(|i| u32::from_le_bytes(bytes[4 * i..][..4].try_into().unwrap())))
}

fn title(address: u64) -> Option<Words> {
    words(|bytes| crate::host::read_into(address as *const u8, bytes))
}

/// Whether the copy has another record than the title. (The number of windows is the culling's.)
fn differs(title: Option<Words>, copy: Option<Words>) -> bool {
    title.zip(copy).is_some_and(|(t, c)| (0..5).any(|i| i != 1 && t[i] != c[i]))
}

/// Keeps what is known of the record at the title's `address` that `list` gives to the card, now and
/// when the list is submitted: its number. Call behind the ask for its refresh.
fn given(list: &HostList, shadow: &Arc<Shadow>, address: u64, culling: bool) -> u32 {
    static NUMBER: AtomicU32 = AtomicU32::new(1);
    let number = NUMBER.fetch_add(1, Relaxed);
    let (from, to) = (address as usize, address as usize + 20);
    let it = Given {
        number,
        frame: crate::frame::current(),
        address,
        copy: shadow.id(),
        kind: shadow.kind(),
        pending: shadow.writes_pending(),
        in_flight: crate::host::flights_write(from, to),
        title_recorded: title(address),
        ..Given::default()
    };
    {
        let mut kept = kept();
        let of = if culling { &mut kept.cullings } else { &mut kept.draws };
        if of.len() == KEPT {
            of.pop_front();
        }
        of.push_back(it);
    }
    let shadow = shadow.clone();
    list.defer_host(move || {
        let (title, copy) = (title(address), words(|bytes| shadow.seen_by_processor(address, bytes)));
        let mut kept = kept();
        let of = if culling { &mut kept.cullings } else { &mut kept.draws };
        if let Some(it) = of.iter_mut().rev().find(|it| it.number == number) {
            (it.title_submitted, it.copy_submitted) = (title, copy);
            if differs(title, copy) && MISSING.fetch_add(1, Relaxed) < TOLD as u64 {
                tracing::warn!(
                    culling,
                    frame = crate::frame::current(),
                    "distant windows: the card has not got the title's record when its list goes out: {it:?}; {}",
                    super::fresh::history(address)
                );
            }
        }
    });
    number
}

/// Records that were not on the card when their list went out.
static MISSING: AtomicU64 = AtomicU64::new(0);

/// The last line of a run.
pub(super) fn say_end() {
    if on() {
        tracing::info!(not_on_the_card = MISSING.load(Relaxed), "distant windows: where their records came from, by the end of the run");
    }
    super::fresh::say_end();
}

/// A draw of distant windows comes next in `list`, its record at the title's `address` in `shadow`:
/// its number for the card to write down.
pub(super) fn draw(list: &HostList, shadow: &Arc<Shadow>, address: u64) -> u32 {
    if on() { given(list, shadow, address, false) } else { 0 }
}

/// The culling writes `len` bytes at the title's `address` in `shadow`, which `list` binds to it: one
/// of its records where there are so few.
pub(super) fn culling(list: &HostList, shadow: &Arc<Shadow>, address: u64, len: u64) {
    if on() && (20..=4096).contains(&len) {
        for at in (0..len / 20).take(4).map(|n| address + 20 * n) {
            given(list, shadow, at, true);
        }
    }
}

/// The line for draw `number`, which the card left out with `read` as its record.
pub(super) fn line(number: u32, read: Words) -> String {
    let kept = kept();
    let Some(draw) = kept.draws.iter().rev().find(|it| it.number == number) else {
        return format!("distant windows: left out draw {number} with {read:?}, of which nothing is kept any more");
    };
    // (The last one before it that could have counted into this record.)
    let culling = kept.cullings.iter().rev().find(|it| it.number < number && it.address == draw.address);
    let near = kept.cullings.iter().rev().find(|it| it.number < number);
    format!(
        "distant windows: left out {draw:?}: the card read {read:?}; its culling: {culling:?}; the last culling before \
         it, whatever its record: {:?}; {}",
        near.map(|it| (it.frame, it.address, it.copy, it.kind)),
        super::fresh::history(draw.address)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (In a process of its own: what is kept is the whole program's.)
    #[test]
    fn a_draw_left_out_is_told_with_what_was_given_to_the_card() {
        if crate::host::test_card::apart_with(&[("JAXE_WINDOW_TRACE", "1")]) {
            return;
        }
        let list = crate::host::stand_in::install().new_list().unwrap();
        // What the title has, and our copy of it in memory of ours.
        let title = vec![[30u32, 0, 0, 0, 0]; 4].leak();
        let copy = vec![[0xbf88_c693u32, 0x3cda_fd11, 7, 8, 9]; 4].leak();
        let at = title.as_ptr() as u64;
        let shadow = Arc::new(Shadow::of_memory(copy.as_mut_ptr().cast(), at, 80));
        std::mem::forget(shadow.clone());
        culling(&list, &shadow, at, 40);
        assert_eq!(kept().cullings.len(), 2, "one for each record");
        let number = draw(&list, &shadow, at + 20);
        let text = line(number, copy[1]);
        assert!(text.contains(&format!("the card read {:?}", copy[1])), "{text}");
        assert!(text.contains("title_recorded: Some([30, 0, 0, 0, 0])") && text.contains("copy_submitted: None"), "{text}");
        list.run_steps_for_test();
        let text = line(number, copy[1]);
        assert!(text.contains(&format!("copy_submitted: Some({:?})", copy[1])), "{text}");
        assert_eq!(MISSING.load(Relaxed), 3, "two of the culling's and the draw's");
        let good = Some([30, 0, 0, 0, 0]);
        assert!(!differs(good, good) && !differs(good, Some([30, 9000, 0, 0, 0])) && !differs(good, None));
        assert!(differs(good, Some([30, 0, 0, 0, 1])) && differs(good, Some([29, 0, 0, 0, 0])));
        assert!(text.contains(&format!("its culling: Some(Given {{ number: {}", number - 1)), "{text}");
        assert!(line(number + 1, [0; 5]).contains("nothing is kept"));
    }
}
