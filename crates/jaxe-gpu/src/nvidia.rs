//! What the picture needs on an NVIDIA card and on no other: the mends of
//! [`jaxe_shader::native::nvidia`], each with a switch of its own. They are chosen once,
//! with the host's device, before the first shader is translated or looked up. A switch changes
//! the keys of the programs its mend is for: those are made anew, the others stay.
//!
//! The project has no NVIDIA card at hand. Where a mend says "seen", somebody else saw it.
use std::sync::atomic::{AtomicBool, Ordering};

use jaxe_shader::native::nvidia;

pub(crate) const VENDOR: u32 = 0x10de;

/// Turns all of them off.
const ALL: &str = "JAXE_NVIDIA_PICTURE";

struct Mend {
    bit: u32,
    /// The switch that turns it off, with 0, `off` or `false`, or on, with 1, `on` or `true`.
    switch: &'static str,
    /// What it is without a word.
    on: bool,
}

const MENDS: &[Mend] = &[
    // Objects black, grey or flashing: LARP #433, #1938 and #2811, on RTX cards of the 20 to 50
    // series. Gone there with it.
    Mend { bit: nvidia::USER_ZERO, switch: "JAXE_NVIDIA_USER_ZERO", on: true },
    // Dark flickering boxes of 16 x 16 pixels in the sun: seen on an RTX 3050 Laptop, driver
    // 621.01, and gone in the game with it (Jaxe 9327d52c).
    Mend { bit: nvidia::SPLIT_LOOPS, switch: "JAXE_NVIDIA_SPLIT_LOOPS", on: true },
    // Stair steps of 16 x 16 pixels in the sun's shadows: LARP #2549 on an RTX 4070 SUPER, Bandaid
    // on RTX 40 and 50. Whole dark tiles: ghostx #432. On the RTX 3050 the picture stayed right
    // with these forms, but nobody compared it with and without.
    Mend { bit: nvidia::SHADOW_TILES, switch: "JAXE_NVIDIA_SHADOW_PAIRS", on: true },
    // Sunlit surfaces that shadow themselves in squares of 16 x 16 pixels: measured by
    // DropItLikeItsHot for one of the 18 programs, ab5455fc6abb804f. The others are its variants.
    Mend { bit: nvidia::SPLIT_FMA, switch: "JAXE_NVIDIA_SPLIT_FMA", on: true },
    // Black dots on lit ground under a lamp, with DLSS or FSR: LARP #716. Not seen on the RTX 3050.
    // The lamps lose their finest shadows for it, and LARP keeps those by default. For whoever
    // sees the dots.
    Mend { bit: nvidia::LAMP_CONTACT, switch: "JAXE_NVIDIA_LAMP_DOTS", on: false },
];

/// The switch that turns [`tiles`] off.
const TILES: &str = "JAXE_NVIDIA_SHADERS";

/// What `value`, a switch's, says: on, off or neither.
fn says(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" => Some(false),
        "1" | "on" | "true" => Some(true),
        _ => None,
    }
}

/// The mends for a card of `vendor`: none but on NVIDIA's.
fn chosen(vendor: u32, switch: impl Fn(&str) -> Option<String>) -> u32 {
    let says = |name| says(switch(name).as_deref());
    if vendor != VENDOR || says(ALL) == Some(false) {
        return 0;
    }
    MENDS.iter().filter(|m| says(m.switch).unwrap_or(m.on)).fold(0, |on, m| on | m.bit)
}

/// Whether a card of `vendor` takes the files of the shader folder's `nvidia` folder.
fn takes_tiles(vendor: u32, switch: impl Fn(&str) -> Option<String>) -> bool {
    vendor == VENDOR && [ALL, TILES].iter().all(|name| says(switch(name).as_deref()) != Some(false))
}

static TAKES_TILES: AtomicBool = AtomicBool::new(false);

/// Whether the lists of the screen's 16 x 16 tiles, for the traced and the sun's shadows, are
/// made by the programs written for waves of 32 lanes (`shader_replace`). As translated two of
/// the five ask for waves of 64, the driver refuses them (0x80070057, seen on an RTX 3050 Laptop,
/// driver 621.01) and their lists are never written.
pub(crate) fn tiles() -> bool {
    TAKES_TILES.load(Ordering::Acquire)
}

/// Chooses the mends for the host's card.
pub(crate) fn init(vendor: u32) {
    let switch = |name: &str| std::env::var(name).ok();
    let on = chosen(vendor, switch);
    nvidia::set(on);
    let tiles = takes_tiles(vendor, switch);
    TAKES_TILES.store(tiles, Ordering::Release);
    if vendor == VENDOR {
        let all = MENDS.iter().map(|m| (m.switch, on & m.bit != 0)).chain([(TILES, tiles)]);
        let (on, off): (Vec<_>, Vec<_>) = all.partition(|m| m.1);
        let names = |some: Vec<(&'static str, bool)>| some.into_iter().map(|m| m.0).collect::<Vec<_>>();
        let (on, off) = (names(on), names(off));
        tracing::info!(?on, ?off, "NVIDIA: the picture's mends for this card ({ALL}=0 turns all off)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is on without a word.
    const ON_ALL: u32 =
        nvidia::USER_ZERO | nvidia::SPLIT_LOOPS | nvidia::SHADOW_TILES | nvidia::SPLIT_FMA;

    #[test]
    fn only_an_nvidia_card_gets_the_mends() {
        assert_eq!(chosen(VENDOR, |_| None), ON_ALL);
        assert!(takes_tiles(VENDOR, |_| None));
        // AMD, Intel, Qualcomm, the software adapter: whatever anybody sets.
        for vendor in [0x1002, 0x8086, 0x5143, 0x1414, 0] {
            for value in [None, Some("1"), Some("0")] {
                let switch = |_: &str| value.map(str::to_owned);
                assert_eq!(chosen(vendor, switch), 0, "{vendor:#x} {value:?}");
                assert!(!takes_tiles(vendor, switch), "{vendor:#x} {value:?}");
            }
        }
    }

    #[test]
    fn each_switch_turns_its_own_mend_off_and_one_turns_off_all() {
        let with = |name: &'static str, value: &'static str| {
            chosen(VENDOR, move |asked| (asked == name).then(|| value.to_owned()))
        };
        for m in MENDS {
            assert_eq!(m.bit.count_ones(), 1);
            for off in ["0", " Off", "false"] {
                assert_eq!(with(m.switch, off), ON_ALL & !m.bit, "{}={off}", m.switch);
            }
            for on in ["1", "ON", "true "] {
                assert_eq!(with(m.switch, on), ON_ALL | m.bit, "{}={on}", m.switch);
            }
        }
        // The lamps keep their finest shadows until somebody asks, and no word is none.
        assert_eq!(with("JAXE_NVIDIA_LAMP_DOTS", ""), ON_ALL);
        assert_eq!(with("JAXE_NVIDIA_LAMP_DOTS", "1") & !ON_ALL, nvidia::LAMP_CONTACT);
        let all_off_but_dots = |asked: &str| match asked {
            ALL => Some("0".to_owned()),
            "JAXE_NVIDIA_LAMP_DOTS" => Some("1".to_owned()),
            _ => None,
        };
        assert_eq!(chosen(VENDOR, all_off_but_dots), 0);
        assert_eq!(with(TILES, "0"), ON_ALL);
        for (name, value, takes) in [(TILES, "0", false), (TILES, "1", true), (ALL, "0", false)] {
            let switch = |asked: &str| (asked == name).then(|| value.to_owned());
            assert_eq!(takes_tiles(VENDOR, switch), takes, "{name}={value}");
        }
        assert_eq!(with(ALL, "0"), 0);
        assert_eq!(with(ALL, ""), ON_ALL);
    }

    /// The codes of the words the host fills in for a program are the shader crate's and one of
    /// this crate's.
    #[test]
    fn the_zero_is_no_other_word_of_the_hosts() {
        use jaxe_shader::emit::{self, sites};
        let mut codes = vec![
            nvidia::ZERO_WORD,
            crate::sampler::ROAD_WORD,
            emit::USER_MEMORY_BASE,
            emit::USER_VIEW_ADDRESS,
            emit::USER_VIEW_ADDRESS + 1,
            emit::USER_VIEW_BIAS,
            emit::USER_GROUP_BASE,
            emit::USER_QUAD_MASK,
        ];
        codes.extend((0..u32::from(sites::RTAS_VIEWS)).map(|k| sites::USER_RTAS + k));
        let all = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), all);
    }
}
