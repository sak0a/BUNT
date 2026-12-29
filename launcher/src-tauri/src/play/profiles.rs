//! The profile cards: one for each series of graphics cards that has a profile, and one for this PC's own card.

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use super::{not_saved, told};
use crate::actions::{Refusal, Reply, reply};
use crate::ctx::Ctx;
use crate::hardware::{Gen, Hardware};
use crate::launch::profile::{SERIES, is_low_end, profile, series, series_profile};
use crate::schema::schema;
use crate::settings::Settings;
use crate::ui::Kind;

const AUTO: &str = "Auto";
const OTHER: &str = "Other";

/// `playProfile`: what the cards and the note under them show. Cards are named as in `$profCards`.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Profile {
    /// The card in use.
    pub picked: &'static str,
    /// This PC's, when the launcher knows its series. No other one can be picked then: the profile follows the card.
    pub own: Option<&'static str>,
    /// This PC's series and its card, for the card that stands for it: "RTX 40" and "RTX 4070".
    family: Option<String>,
    model: Option<String>,
    /// The profile for any card is in use instead: `GenericProfile`.
    generic: bool,
    /// An RX 400 or 500, which has an automatic profile of its own.
    pub polaris: bool,
    /// The choices for older graphics cards are of use here.
    legacy: bool,
    /// `Get-Profile` is *Low end*.
    low: bool,
    /// Under 8 GB of video memory, where Series S helps.
    small: bool,
}

/// The card for a series: the ones without a card share *Auto*.
fn card(series: &'static str) -> &'static str {
    match series {
        "RX 5000" | OTHER => series,
        _ if SERIES.contains(&series) => series,
        _ => AUTO,
    }
}

/// The card of this PC, `None` when its series is not known.
fn own(hardware: &Hardware) -> Option<&'static str> {
    let series = series(hardware);
    (series != OTHER).then(|| card(series))
}

/// "RTX 40" for `RTX 40xx`, "GTX 900" for `GTX 9xx`.
fn family(series: &str) -> String {
    match series.strip_suffix("xx") {
        Some("GTX 9") => "GTX 900".to_owned(),
        Some(series) => series.to_owned(),
        None => series.to_owned(),
    }
}

/// The card's name without its maker's.
fn model(gpu: &str) -> Option<String> {
    static MAKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:NVIDIA\s+)?GeForce\s+|^AMD\s+Radeon\s+").expect("a valid pattern")
    });
    let model = MAKER.replace(gpu, "");
    let says_something = !model.is_empty() && !model.eq_ignore_ascii_case("Graphics");
    says_something.then(|| model.into_owned())
}

/// `$legacyVisible`.
pub fn is_legacy(hardware: &Hardware, settings: &Settings) -> bool {
    static OLD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)\bGTX\s*(?:10[5-8]0|16[356]0)(?:Ti|M|SUPER)?\b",
            r"|\bVega\s*(?:56|64)\b",
        ))
        .expect("a valid pattern")
    });
    static SMALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\bRTX\s*(?:2060|3050)(?:Ti|SUPER)?\b").expect("a valid pattern")
    });
    let Hardware {
        gpu, generation, ..
    } = hardware;
    let is_small = (1..=8).contains(&hardware.vram_gb)
        && (matches!(generation, Gen::Rdna2 | Gen::Rdna3) || SMALL.is_match(gpu));
    !settings.is("LegacyGpu", "Auto")
        || OLD.is_match(gpu)
        || matches!(generation, Gen::Polaris | Gen::Rdna1)
        || is_small
}

/// `hardware` is this PC's, `ruled` the same as the profile rules in use see it.
pub fn read(hardware: &Hardware, ruled: &Hardware, settings: &Settings) -> Profile {
    let series = series(hardware);
    let own = own(hardware);
    Profile {
        picked: card(series_profile(hardware, settings)),
        own,
        family: own.map(|_| family(series)),
        model: own.and_then(|_| model(&hardware.gpu)),
        generic: settings.on("GenericProfile"),
        polaris: hardware.generation == Gen::Polaris,
        legacy: is_legacy(hardware, settings),
        low: is_low_end(ruled, settings),
        small: (1..8).contains(&ruled.vram_gb) && ruled.classic_vram_gb.is_none(),
    }
}

/// `Get-Profile`.
pub fn tier(hardware: &Hardware, settings: &Settings) -> &'static str {
    profile(hardware, settings)
}

pub fn tell(ctx: &Ctx) {
    let settings = ctx.settings();
    let (hardware, ruled) = (ctx.machine.get(), ctx.machine.for_rules(&settings));
    ctx.fact("playProfile", &read(&hardware, &ruled, &settings));
}

/// Picking a card, which only a PC with an unknown one can do, puts every setting that has the choice *Profile* back to
/// it, so that the profile's own values apply. An ultrawide size stays: it has no such choice. The card of this PC only
/// ends the profile for any card and keeps every choice.
pub fn pick(ctx: &Ctx, name: &str) -> Reply {
    let hardware = ctx.machine.get();
    let picked = [SERIES[0], SERIES[1], SERIES[2], OTHER];
    let mut changes = vec![("GenericProfile", "Off")];
    match own(&hardware) {
        Some(own) if own == name => {}
        Some(_) => return Err(Refusal::Unknown),
        None => {
            let picked = picked.into_iter().find(|card| *card == name);
            let picked = picked.ok_or(Refusal::Unknown)?;
            changes.push(("Profile", if picked == OTHER { AUTO } else { picked }));
            let follows = |key: &&str| schema().choices(key).iter().any(|c| c == "Profile");
            let rows = schema().visible().filter(follows);
            changes.extend(rows.map(|key| (key, "Profile")));
        }
    }
    match ctx.change(&changes) {
        Ok(_) => reply(()),
        Err(error) => told(Kind::Warning, not_saved(&error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    fn card(gpu: &str, generation: Gen, vram_gb: u32) -> Hardware {
        Hardware {
            gpu: gpu.into(),
            generation,
            vram_gb,
            ram_gb: 32,
            ..Hardware::default()
        }
    }

    fn see(pc: &Hardware, settings: &Settings) -> Profile {
        read(pc, pc, settings)
    }

    #[test]
    fn a_known_card_is_in_use_whatever_was_picked_before() {
        let test = testing::ctx("play-profile");
        let pc = card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16);
        test.change(&[("Profile", "RX 6000")]).unwrap();
        let settings = test.settings();
        let now = see(&pc, &settings);
        assert_eq!(
            (now.picked, now.own, now.low, now.generic, now.legacy),
            ("RX 9000", Some("RX 9000"), false, false, false)
        );
        assert_eq!(now.model.as_deref(), Some("RX 9070 XT"));
        // Only an unknown card follows the pick. The file may have it in another case, as PowerShell compares.
        test.change(&[("Profile", "rx 6000")]).unwrap();
        let settings = test.settings();
        let now = see(&Hardware::default(), &settings);
        assert_eq!((now.picked, now.own), ("RX 6000", None));
        assert_eq!((now.family, now.model), (None, None));
    }

    #[test]
    fn a_card_without_a_profile_of_its_own_shows_its_name_on_auto() {
        let test = testing::ctx("play-names");
        let settings = test.settings();
        let shown = |gpu: &str, generation| {
            let now = see(&card(gpu, generation, 8), &settings);
            (
                now.picked,
                now.own,
                now.family.unwrap_or_default(),
                now.model.unwrap_or_default(),
            )
        };
        for (gpu, generation, name, family, model) in [
            (
                "NVIDIA GeForce RTX 4070",
                Gen::Other,
                AUTO,
                "RTX 40",
                "RTX 4070",
            ),
            (
                "NVIDIA GeForce GTX 980 Ti",
                Gen::Other,
                AUTO,
                "GTX 900",
                "GTX 980 Ti",
            ),
            (
                "AMD Radeon RX 580 2048SP",
                Gen::Polaris,
                AUTO,
                "RX 400/500",
                "RX 580 2048SP",
            ),
            (
                "AMD Radeon RX 5700 XT",
                Gen::Rdna1,
                "RX 5000",
                "RX 5000",
                "RX 5700 XT",
            ),
            ("AMD Radeon Graphics", Gen::Rdna3, "RX 7000", "RX 7000", ""),
        ] {
            let expected = (name, Some(name), family.to_owned(), model.to_owned());
            assert_eq!(shown(gpu, generation), expected, "{gpu}");
        }
        let expected = (OTHER, None, String::new(), String::new());
        assert_eq!(shown("Matrox G200", Gen::Other), expected);
    }

    #[test]
    fn the_choices_for_older_cards_show_where_they_are_of_use() {
        let test = testing::ctx("play-legacy");
        let legacy = |gpu: &str, generation, vram| {
            see(&card(gpu, generation, vram), &test.settings()).legacy
        };
        for (gpu, generation, vram, expected) in [
            ("NVIDIA GeForce GTX 1060 6GB", Gen::Other, 6, true),
            ("NVIDIA GeForce GTX 1650 SUPER", Gen::Other, 4, true),
            ("Radeon RX Vega 56", Gen::Other, 8, true),
            ("AMD Radeon RX 5700 XT", Gen::Rdna1, 8, true),
            ("AMD Radeon RX 6600", Gen::Rdna2, 8, true),
            ("NVIDIA GeForce RTX 3050", Gen::Other, 8, true),
            ("NVIDIA GeForce RTX 3060", Gen::Other, 8, false),
            ("AMD Radeon RX 9070 XT", Gen::Rdna4, 16, false),
            ("AMD Radeon RX 9060 XT", Gen::Rdna4, 8, false),
            ("AMD Radeon RX 6600", Gen::Rdna2, 0, false),
        ] {
            assert_eq!(legacy(gpu, generation, vram), expected, "{gpu} {vram}");
        }
        test.change(&[("LegacyGpu", "Off")]).unwrap();
        assert!(legacy("AMD Radeon RX 9070 XT", Gen::Rdna4, 16));
    }

    #[test]
    fn only_a_small_card_that_was_really_measured_is_offered_series_s() {
        let test = testing::ctx("play-small");
        let settings = test.settings();
        let small = |hardware: &Hardware| see(hardware, &settings).small;
        assert!(small(&card("Radeon RX 6500 XT", Gen::Rdna2, 4)));
        assert!(!small(&card("Radeon RX 6600", Gen::Rdna2, 8)));
        assert!(!small(&card("", Gen::Other, 0)));
        let capped = Hardware {
            classic_vram_gb: Some(4),
            ..card("Radeon RX 7900 XTX", Gen::Rdna3, 4)
        };
        assert!(!small(&capped));
    }

    const OWN: [(&str, &str); 6] = [
        ("Resolution", "1440p"),
        ("Ultrawide", "3440x1440 (21:9)"),
        ("D_reflection_quality", "ultra"),
        ("Upscaler", "XeSS"),
        ("Overlay", "On"),
        ("Extra", "JAXE_A=1"),
    ];

    #[test]
    fn picking_a_card_resets_what_follows_the_profile_and_nothing_else() {
        let test = testing::ctx("play-pick");
        test.machine.set(card("Matrox G200", Gen::Other, 8));
        test.change(&OWN).unwrap();
        test.change(&[("GenericProfile", "On")]).unwrap();
        pick(&test, "RX 9000").unwrap();
        let settings = test.settings();
        assert_eq!(settings.get("Profile"), "RX 9000");
        assert_eq!(settings.get("GenericProfile"), "Off");
        assert_eq!(settings.get("Resolution"), "Profile");
        assert_eq!(settings.get("D_reflection_quality"), "Profile");
        for (key, value) in [OWN[1], OWN[4], OWN[5]] {
            assert_eq!(settings.get(key), value, "{key}");
        }
        pick(&test, OTHER).unwrap();
        assert_eq!(test.settings().get("Profile"), AUTO);
        for name in ["RX 5000", AUTO, "RX 400/500", ""] {
            assert_eq!(pick(&test, name), Err(Refusal::Unknown), "{name}");
        }
    }

    #[test]
    fn a_known_card_only_leaves_the_profile_for_any_card_and_keeps_every_choice() {
        let test = testing::ctx("play-back");
        test.machine
            .set(card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16));
        test.change(&OWN).unwrap();
        test.change(&[("GenericProfile", "On")]).unwrap();
        let pc = test.machine.get();
        let now = see(&pc, &test.settings());
        assert_eq!((now.picked, now.generic), (OTHER, true));
        // A card that is not this PC's cannot be picked, also not by an old window.
        assert_eq!(pick(&test, "RX 7000"), Err(Refusal::Unknown));
        assert!(test.settings().on("GenericProfile"));
        pick(&test, "RX 9000").unwrap();
        let settings = test.settings();
        for (key, value) in OWN {
            assert_eq!(settings.get(key), value, "{key}");
        }
        assert_eq!(see(&pc, &settings).picked, "RX 9000");
    }
}
