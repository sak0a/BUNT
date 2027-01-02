//! What suits a PC: the profile, the size and the frame rate for the choice *Profile*.

use std::sync::OnceLock;

use regex::Regex;

use crate::hardware::{Gen, Hardware, Screen};
use crate::settings::Settings;

/// `$SeriesProfiles`: what can be picked where the launcher does not know the card.
pub const SERIES: [&str; 3] = ["RX 9000", "RX 7000", "RX 6000"];

/// `$hw.Gen` as the PowerShell launcher has it.
pub fn generation(gen_: Gen) -> &'static str {
    match gen_ {
        Gen::Rdna4 => "RDNA4",
        Gen::Rdna35 => "RDNA3.5",
        Gen::Rdna3 => "RDNA3",
        Gen::Rdna2 => "RDNA2",
        Gen::Rdna1 => "RDNA1",
        Gen::Polaris => "Polaris",
        Gen::Other => "Other",
    }
}

/// `Get-Series`. The names of other makers' cards are labels only: they never stand for something a card can do.
pub fn series(hw: &Hardware) -> &'static str {
    match hw.generation {
        Gen::Rdna4 => "RX 9000",
        Gen::Rdna3 | Gen::Rdna35 => "RX 7000",
        Gen::Rdna2 => "RX 6000",
        Gen::Rdna1 => "RX 5000",
        Gen::Polaris => "RX 400/500",
        Gen::Other => label(&hw.gpu),
    }
}

fn label(gpu: &str) -> &'static str {
    static LABELS: OnceLock<[(Regex, &str); 10]> = OnceLock::new();
    let labels = LABELS.get_or_init(|| {
        [
            (r"\bGTX\s*9\d{2}(?:Ti|M)?\b", "GTX 9xx"),
            (r"\bGTX\s*10\d{2}(?:Ti|M)?\b", "GTX 10xx"),
            (r"\bGTX\s*16\d{2}(?:Ti|SUPER)?\b", "GTX 16xx"),
            (r"\bRTX\s*20[1-9]\d(?:Ti|SUPER)?\b", "RTX 20xx"),
            (r"\bRTX\s*30[1-9]\d(?:Ti|SUPER)?\b", "RTX 30xx"),
            (r"\bRTX\s*40[1-9]\d(?:Ti|SUPER)?\b", "RTX 40xx"),
            (r"\bRTX\s*50[1-9]\d(?:Ti|SUPER)?\b", "RTX 50xx"),
            (r"\b(?:NVIDIA|GeForce)\b", "NVIDIA"),
            (r"\bIntel(?:\(R\))?\s+Arc\b", "Intel Arc"),
            (r"\b(?:RX\s+)?Vega\s*(?:56|64)\b", "Vega"),
        ]
        .map(|(pattern, name)| {
            let pattern = Regex::new(&format!("(?i){pattern}")).expect("a valid pattern");
            (pattern, name)
        })
    });
    let hit = labels.iter().find(|(pattern, _)| pattern.is_match(gpu));
    hit.map_or("Other", |(_, name)| name)
}

/// The series some upscalers are made for, when the card's name and its generation say the same: 6, 7 or 9.
pub fn upscaler_series(hw: &Hardware) -> Option<u32> {
    static NUMBER: OnceLock<Regex> = OnceLock::new();
    let number =
        NUMBER.get_or_init(|| Regex::new(r"(?i)\bRX\s*([679])\d{3}").expect("a valid pattern"));
    let wanted = match hw.generation {
        Gen::Rdna2 => "6",
        Gen::Rdna3 => "7",
        Gen::Rdna4 => "9",
        _ => return None,
    };
    // PowerShell looks for the one number, wherever it is.
    let mut names = number.captures_iter(&hw.gpu);
    (hw.is_amd && names.any(|name| &name[1] == wanted)).then(|| wanted.parse().ok())?
}

/// `Get-SeriesProfile`: the card's series. A pick only counts where the card is unknown.
pub fn series_profile(hw: &Hardware, s: &Settings) -> &'static str {
    if s.on("GenericProfile") {
        return "Other";
    }
    let own = series(hw);
    let picked = SERIES.iter().find(|name| s.is("Profile", name));
    match picked {
        Some(name) if own == "Other" => name,
        _ => own,
    }
}

/// `Get-Profile -eq 'Low end'`. Video memory decides; RAM only below 16 GB (a 16 GB PC reports about 15.9).
pub fn is_low_end(hw: &Hardware, s: &Settings) -> bool {
    static LAPTOPS: OnceLock<[Regex; 2]> = OnceLock::new();
    let [always, updated] = LAPTOPS.get_or_init(|| {
        [
            r"(?i)RX\s*\d{4}\s*M\b|Radeon\s*\d{3}M|8\d0M",
            r"(?i)RX\s*\d{4}\s*S\b|\bLaptop GPU\b",
        ]
        .map(|pattern| Regex::new(pattern).expect("a valid pattern"))
    });
    let laptop =
        always.is_match(&hw.gpu) || (!s.is("ProfileRules", "Classic") && updated.is_match(&hw.gpu));
    hw.vram_gb < 10 || hw.ram_gb < 15 || laptop
}

/// `Get-Profile`.
pub fn profile(hw: &Hardware, s: &Settings) -> &'static str {
    if is_low_end(hw, s) {
        "Low end"
    } else {
        "High end"
    }
}

/// `Get-ProfileDisplay`: what *Profile* and *Monitor* stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Display {
    pub resolution: &'static str,
    pub monitor: &'static str,
    pub quality: &'static str,
    pub cap: &'static str,
    pub monitor_above_quality: bool,
}

/// `lighter`: an older card on its own profile gets 1080p at most, less with under 8 GB, and the *Performance* scale.
pub fn display(hw: &Hardware, s: &Settings, screen: Screen, lighter: bool) -> Display {
    let Screen { width, height } = screen;
    let monitor_above_quality = (1920..2880).contains(&width);
    let rdna2 = hw.generation == Gen::Rdna2;
    // One output limit within the supported sizes, also on smaller and wider displays.
    let mut fitting = height.min((u64::from(width) * 9 / 16) as u32);
    // An RX 400 or 500 keeps 1080p with 4 GB too.
    if lighter && hw.generation != Gen::Polaris {
        fitting = fitting.min(match hw.vram_gb {
            ..6 => 720,
            6..8 => 936,
            _ => 1080,
        });
    }
    let limit = match fitting {
        1080.. => "1080p",
        936.. => "936p",
        _ => "720p",
    };
    if s.is("ProfileRules", "Classic") {
        // Older setups used the desktop height for both Profile and Monitor.
        let monitor = match height {
            2160.. if hw.vram_gb >= 10 => "Game",
            1440.. => "1440p",
            _ => "1080p",
        };
        return Display {
            resolution: if lighter { limit } else { monitor },
            monitor,
            quality: match (lighter, rdna2) {
                (true, _) => "Performance",
                (_, true) => "Quality",
                _ => "Monitor",
            },
            cap: "60",
            monitor_above_quality,
        };
    }
    let monitor = match fitting {
        2160.. if hw.vram_gb >= 10 => "Game",
        1440.. => "1440p",
        _ => limit,
    };
    let low = is_low_end(hw, s);
    let resolution = if !lighter && !low && hw.vram_gb >= 16 && fitting >= 1440 {
        "1440p"
    } else {
        limit
    };
    // The lighter tier must not request more pixels than the 10-15 GB Quality path. Keep the engine's lower scale
    // made from the monitor on wide screens (1920 / desktop width, or 0.5 outside its supported range).
    let quality = if lighter {
        "Performance"
    } else if rdna2 || resolution == "720p" || (!low && hw.vram_gb < 16) {
        "Quality"
    } else if low {
        match width {
            3840.. | ..1920 => "Performance",
            1920..=2880 => "Quality",
            _ => "Monitor",
        }
    } else {
        "Monitor"
    };
    Display {
        resolution,
        monitor,
        quality,
        cap: if (1..12).contains(&hw.threads) {
            "40"
        } else {
            "60"
        },
        monitor_above_quality,
    }
}

/// `Get-ThemeHex`: accent and background of a theme for the game's own F1 and F10 overlays.
pub fn theme_colors(theme: &str) -> (&'static str, &'static str) {
    let colors = [
        ("Purple", "#FFA846", "#3A1A5C"),
        ("Midnight", "#38BDF8", "#131A24"),
        ("Santos", "#34D399", "#161B19"),
        ("Gold", "#EAB308", "#121216"),
        ("Synth", "#EC4899", "#180E26"),
        ("Slate", "#CBD5E1", "#1C1D21"),
    ];
    let hit = colors
        .iter()
        .find(|(name, ..)| name.eq_ignore_ascii_case(theme));
    hit.map_or(("#ED1C24", "#161619"), |(_, accent, back)| (accent, back))
}
