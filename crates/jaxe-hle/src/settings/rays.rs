//! `JAXE_RAY_TRACING`: more of the title's own ray tracing than its console has, for the launcher's row "Ray tracing".
//!
//! - `pro`: the sun, the lamps and the far lamps cast their shadows by rays at the levels the title's own preset for the
//!   PS5 Pro has. Those three and nothing else of it: `--console ps5-pro` changes detail as well, puts bounced light at
//!   High and the sun's shadow maps at Low.
//! - `finest`: these three, bounced light at High, and its probes half as far apart (`crate::probes`).
//!
//! It goes before the settings file, as every variable here does. Unset, the title gets what it got without it, to the
//! byte. So it does with a word that is neither, and with ray tracing off.
use super::{Opt, parse};
use jaxe_game::settings::Setting;

pub(crate) const SWITCH: &str = "JAXE_RAY_TRACING";

const SHADOWS: [(&str, &str); 3] =
    [("rt_directional_shadows", "high"), ("rt_local_shadows", "high"), ("rt_lod_light_shadows", "on")];
const LIGHT: (&str, &str) = ("global_illumination_quality", "high");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rays {
    Pro,
    Finest,
}

fn word(said: Option<&str>) -> Option<Rays> {
    match said?.trim().to_ascii_lowercase().as_str() {
        "pro" => Some(Rays::Pro),
        "finest" => Some(Rays::Finest),
        _ => None,
    }
}

/// What the variable says, for the menu and the log.
pub(super) fn said() -> String {
    std::env::var(SWITCH).unwrap_or_default().trim().to_owned()
}

/// The value it gives the option `key`, by its text.
fn given(rays: Option<Rays>, key: &str) -> Option<&'static str> {
    let light = (rays == Some(Rays::Finest)).then_some(&LIGHT);
    rays?;
    SHADOWS.iter().chain(light).find(|(k, _)| *k == key).map(|(_, value)| *value)
}

/// As `super::env` answers.
pub(super) fn env(s: &Setting) -> Option<(String, f64, bool)> {
    let text = given(word(Some(&said())), s.key)?;
    let i = parse(s, text).flatten()?;
    Some((text.to_owned(), s.choices[i].value, true))
}

/// Takes what it gave back, and tells why. Before the title's first settings.
pub(super) fn leave(opts: &mut [Opt], why: &str) {
    let mut left = false;
    for o in opts.iter_mut().filter(|o| o.def.env == Some(SWITCH)) {
        left |= o.env.take().is_some();
    }
    if left {
        println!("ray tracing    as the level has it: {why}");
        tracing::info!(why, "ray tracing: {SWITCH}={} is left out", said());
    }
}

/// The line of the log.
pub(super) fn tell(opts: &[Opt]) {
    let fixed = |o: &Opt| Some(format!("{}={}", o.def.key, o.env.as_ref()?.0));
    let all: Vec<_> = opts.iter().filter(|o| o.def.env == Some(SWITCH)).filter_map(fixed).collect();
    if !all.is_empty() {
        println!("ray tracing    {}: {}", said(), all.join(", "));
    } else if !said().is_empty() && word(Some(&said())).is_none() {
        tracing::warn!("ray tracing: {SWITCH}={} is neither `pro` nor `finest`, not used", said());
    }
}

/// Whether the light's probes are to be closer together, with what [`leave`] left.
pub(crate) fn finest() -> bool {
    word(Some(&said())) == Some(Rays::Finest)
        && super::state().as_ref().is_some_and(|s| s.opts.iter().any(|o| o.def.key == LIGHT.0 && o.env.is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jaxe_game::settings::SETTINGS;

    fn all(said: Option<&str>) -> Vec<(&'static str, &'static str)> {
        SETTINGS.iter().filter_map(|s| Some((s.key, given(word(said), s.key)?))).collect()
    }

    #[test]
    fn each_word_gives_its_settings_and_no_other_and_no_word_gives_none() {
        for none in [None, Some(""), Some("level"), Some("1"), Some("high"), Some("ps5")] {
            assert_eq!(all(none), [], "{none:?}");
        }
        let sorted = |mut v: Vec<_>| {
            v.sort_unstable();
            v
        };
        assert_eq!(sorted(all(Some(" Pro "))), sorted(SHADOWS.to_vec()));
        assert_eq!(sorted(all(Some("finest"))), sorted(SHADOWS.into_iter().chain([LIGHT]).collect()));
    }

    #[test]
    fn every_value_is_one_the_option_has_and_the_menu_knows_who_gave_it() {
        for (key, value) in SHADOWS.into_iter().chain([LIGHT]) {
            let s = SETTINGS.iter().find(|s| s.key == key).unwrap();
            assert!(parse(s, value).flatten().is_some(), "{key}={value}");
        }
        let named: Vec<_> = SETTINGS.iter().filter(|s| s.env == Some(SWITCH)).map(|s| s.key).collect();
        assert_eq!(named.len(), 4, "{named:?}");
        assert!(SHADOWS.iter().chain([&LIGHT]).all(|(key, _)| named.contains(key)));
    }
}
