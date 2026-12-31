//! What the picture needs on an NVIDIA card and on no other: the mends of
//! [`jaxe_shader::native::nvidia`], each with the switch that turns it off. They are chosen once,
//! with the host's device, before the first shader is translated or looked up. A switch changes
//! the keys of the programs its mend is for: those are made anew, the others stay.
//!
//! The project has no NVIDIA card at hand. Where a mend says "seen", somebody else saw it.
use jaxe_shader::native::nvidia;

pub(crate) const VENDOR: u32 = 0x10de;

/// Turns all of them off.
const ALL: &str = "JAXE_NVIDIA_PICTURE";

struct Mend {
    bit: u32,
    /// The switch that turns it off, with 0, `off` or `false`.
    switch: &'static str,
}

const MENDS: &[Mend] = &[
    // Objects black, grey or flashing: LARP #433, #1938 and #2811, on RTX cards of the 20 to 50
    // series. Gone there with it.
    Mend { bit: nvidia::USER_ZERO, switch: "JAXE_NVIDIA_USER_ZERO" },
    // Dark flickering boxes of 16 x 16 pixels in the sun: seen on an RTX 3050 Laptop, driver
    // 621.01, and gone in the game with it (Jaxe 9327d52c).
    Mend { bit: nvidia::SPLIT_LOOPS, switch: "JAXE_NVIDIA_SPLIT_LOOPS" },
    // Stair steps of 16 x 16 pixels in the sun's shadows: LARP #2549 on an RTX 4070 SUPER, Bandaid
    // on RTX 40 and 50. Whole dark tiles: ghostx #432. On the RTX 3050 the picture stayed right
    // with these forms, but nobody compared it with and without.
    Mend { bit: nvidia::SHADOW_TILES, switch: "JAXE_NVIDIA_SHADOW_PAIRS" },
];

/// Whether `value`, a switch's, says off.
pub(crate) fn says_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false"))
}

/// The mends for a card of `vendor`: none but on NVIDIA's.
fn chosen(vendor: u32, switch: impl Fn(&str) -> Option<String>) -> u32 {
    let off = |name| says_off(switch(name).as_deref());
    if vendor != VENDOR || off(ALL) {
        return 0;
    }
    MENDS.iter().filter(|m| !off(m.switch)).fold(0, |on, m| on | m.bit)
}

/// Chooses the mends for the host's card.
pub(crate) fn init(vendor: u32) {
    let on = chosen(vendor, |name| std::env::var(name).ok());
    nvidia::set(on);
    if vendor == VENDOR {
        let off: Vec<_> = MENDS.iter().filter(|m| on & m.bit == 0).map(|m| m.switch).collect();
        tracing::info!(
            on = MENDS.len() - off.len(),
            ?off,
            "NVIDIA: the picture's mends for this card ({ALL}=0 turns all off)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON_ALL: u32 = nvidia::USER_ZERO | nvidia::SPLIT_LOOPS | nvidia::SHADOW_TILES;

    #[test]
    fn only_an_nvidia_card_gets_the_mends() {
        assert_eq!(chosen(VENDOR, |_| None), ON_ALL);
        // AMD, Intel, Qualcomm, the software adapter: whatever anybody sets.
        for vendor in [0x1002, 0x8086, 0x5143, 0x1414, 0] {
            for value in [None, Some("1"), Some("0")] {
                assert_eq!(chosen(vendor, |_| value.map(str::to_owned)), 0, "{vendor:#x} {value:?}");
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
            assert_eq!(with(m.switch, "1"), ON_ALL);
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
