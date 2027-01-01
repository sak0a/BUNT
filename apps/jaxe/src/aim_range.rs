//! How far the title looks for things while the player aims (`JAXE_AIM_RANGE`, build 1.0.2.1 only).
//!
//! What is loaded and drawn, and how fine, goes by distance. As the camera zooms in the title stretches those
//! distances by as much as it magnifies: `tan(22.5) / tan(half the camera's height in degrees)`, never below 1,
//! so 1.31 for an aim over the shoulder at 35 degrees and 5.5 through a scope at 8.6. A thing keeps its detail
//! on the screen that way. For the first ten frames of an aim it adds a margin of 80 on top (metres, it
//! seems), to have things at hand before the zoom gets there, and takes it back at once. Each aim so brings in
//! much in one frame and lets go of it in another, and both can be long ones.
//!
//! - `margin`: no such margin. What is there while the player aims is the title's choice, only it comes with
//!   the zoom and not ahead of it.
//! - `less`: nor do the distances grow before the zoom is [`SHOULDER`], and from there on by that much less. An
//!   aim over the shoulder changes nothing of what is loaded and drawn. But it is seen larger, so things are
//!   up to 1.31 times as coarse on the screen as the title has them, in a scope too.
//! - `count`: all is the title's own, and the log says how often the player aimed, as with the other two.
//!
//! Anything else leaves the title's code alone. Neither was measured here yet.
//!
//! The camera, the weapon and the input stay as they are. Which render targets there are does not hang on
//! these distances.
//!
//! The places and what they do are geanpn's (larp-more-better, pull request 120, and PengVIn, patch d6752aff; by way
//! of Hustler-AMD `aim.rs` and Tequila `aim_selection.rs`, all GPL-3.0-or-later). Theirs give 1 for every
//! aim, and through a scope things in the distance go missing, or for none through a scope, where the distances
//! then jump as the zoom passes 35 degrees. The rule here has no jump, and the code is our own.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::time::Instant;

use jaxe_loader::{call_site, patch};

const SWITCH: &str = "JAXE_AIM_RANGE";
/// BLAKE3 of build 1.0.2.1's image, the only one the offsets describe.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `fn(degrees) -> how much farther`, and the call of it where the distances are worked out.
const STRETCH: usize = 0x329_8360;
const CALL: (usize, [u8; 5]) = (0x3E5_7405, [0xE8, 0x56, 0x0F, 0x44, 0xFF]);
/// `vmovss [+0x6C69808], xmm0`: the margin.
const MARGIN: (usize, [u8; 8]) = (0x3E5_7433, [0xC5, 0xFA, 0x11, 0x05, 0xCD, 0x23, 0xE1, 0x02]);
/// A byte, 1 while the player aims.
const AIMS: usize = 0x98D_7819;

/// What the title stretches the distances by at 35 degrees, which is the aim over the shoulder.
const SHOULDER: f32 = 1.3137;
/// The zoom takes 374 to 382 ms to go back (geanpn's records). A camera that does not go back is not aimed with.
const GOES_BACK_US: u64 = 400_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Way {
    Count,
    Margin,
    Less,
}

fn asked(value: Option<&str>) -> Option<Way> {
    match value
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "count" => Some(Way::Count),
        "margin" => Some(Way::Margin),
        "less" => Some(Way::Less),
        _ => None,
    }
}

const IDLE: u64 = 0;
const AIMING: u64 = u64::MAX;

/// Whether the player aims, or the zoom of the last aim still goes back: [`IDLE`], [`AIMING`], or until when.
/// (The title asks on any of its threads.)
struct Aim(AtomicU64);

impl Aim {
    /// At `now_us` the title's byte is `aims` and its own answer `own`: whether this is part of an aim, and
    /// whether it begins with it.
    fn look(&self, aims: u8, own: f32, now_us: u64) -> (bool, bool) {
        let next = |was: u64| match aims {
            1 => AIMING,
            // (Also where it is no number.)
            0 if own > 1.0 => match was {
                AIMING => now_us + GOES_BACK_US,
                until if now_us < until => until,
                _ => IDLE,
            },
            _ => IDLE,
        };
        let was = self
            .0
            .fetch_update(Relaxed, Relaxed, |was| Some(next(was)))
            .unwrap_or_else(|was| was);
        (next(was) != IDLE, aims == 1 && was != AIMING)
    }
}

/// How much farther the title is to look, where it would by `own`.
fn stretched(way: Way, aim: bool, own: f32) -> f32 {
    if way == Way::Less && aim && own > 1.0 {
        (own / SHOULDER).max(1.0)
    } else {
        own
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static WAY: OnceLock<Way> = OnceLock::new();
static AIM: Aim = Aim(AtomicU64::new(IDLE));
/// Aims so far, and the most the title asked for in the last of them and the most it got, as the bits of a float.
static TIMES: AtomicU64 = AtomicU64::new(0);
static MOST: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

/// In place of the title's function at [`CALL`].
extern "system" fn stretch(degrees: f32) -> f32 {
    let base = BASE.load(Acquire);
    // SAFETY: placed only in the image at `base`, whose function and byte these are ([`place`]).
    let (own, aims) = unsafe {
        let title: extern "system" fn(f32) -> f32 = std::mem::transmute(base + STRETCH);
        (title(degrees), ((base + AIMS) as *const u8).read_volatile())
    };
    static START: OnceLock<Instant> = OnceLock::new();
    let now_us = START.get_or_init(Instant::now).elapsed().as_micros() as u64;
    let way = WAY.get().copied().unwrap_or(Way::Count);
    let (aim, begins) = AIM.look(aims, own, now_us);
    let given = stretched(way, aim, own);
    if begins {
        let before = MOST
            .each_ref()
            .map(|most| f32::from_bits(most.swap(0, Relaxed)));
        told(TIMES.fetch_add(1, Relaxed), before, way);
    }
    if aim {
        // (Above 0 the bits of floats are in their order.)
        for (most, value) in MOST.iter().zip([own, given]) {
            most.fetch_max(value.max(0.0).to_bits(), Relaxed);
        }
    }
    given
}

/// Another aim begins, with so many over: says of every tenth, and of the first, what the title asked for.
fn told(over: u64, [own, given]: [f32; 2], way: Way) {
    if over == 1 || (over > 0 && over.is_multiple_of(10)) {
        tracing::info!(
            aims = over,
            ?way,
            "aim range: in the last aim the game looked {own:.2} times as far, {given:.2} given ({SWITCH})"
        );
    }
}

/// Changes the image at `base`, all of it or nothing.
///
/// # Safety
/// The mapped image of [`BUILD`]; no thread of the title runs yet.
unsafe fn place(base: usize, way: Way) -> Result<(), String> {
    let why = |at: usize| move |e| format!("title+{at:#x}: {e}");
    // SAFETY: by the contract; `patch` and `call_site` compare the code first.
    unsafe {
        if way != Way::Count {
            patch(base + MARGIN.0, &MARGIN.1, &[0x90; 8]).map_err(why(MARGIN.0))?;
        }
        let was = BASE.swap(base, AcqRel);
        call_site(base + CALL.0, &CALL.1, stretch as *const () as usize).map_err(|e| {
            BASE.store(was, Release);
            if way != Way::Count
                && let Err(e) = patch(base + MARGIN.0, &[0x90; 8], &MARGIN.1)
            {
                tracing::error!(
                    "aim range: title+{:#x} did not get its own code back: {e}",
                    MARGIN.0
                );
            }
            why(CALL.0)(e)
        })
    }
}

/// # Safety
/// As [`place`], for an image of any build.
pub(crate) unsafe fn install(blake3_hex: &str, base: usize) {
    let value = std::env::var(SWITCH).ok();
    let Some(way) = asked(value.as_deref()) else {
        if value.is_some_and(|v| !matches!(v.trim(), "" | "0" | "off")) {
            tracing::warn!(
                "aim range: {SWITCH} is margin, less or count: all stays the game's own"
            );
        }
        return;
    };
    if !blake3_hex.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("aim range: not known for this build, all stays the game's own ({SWITCH})");
        return;
    }
    let _ = WAY.set(way);
    // SAFETY: by the contract, and the build is the one.
    match unsafe { place(base, way) } {
        Ok(()) => tracing::info!(
            "aim range: {} ({SWITCH})",
            match way {
                Way::Count => "the game's own, its aims are counted",
                Way::Margin => "nothing more is brought in for the first frames of an aim",
                Way::Less =>
                    "nothing more is brought in for the first frames of an aim, nor for one over the shoulder",
            }
        ),
        Err(why) => tracing::warn!("aim range: {why}: all stays the game's own ({SWITCH})"),
    }
}

#[cfg(test)]
mod tests;
