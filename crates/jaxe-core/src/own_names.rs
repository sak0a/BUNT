//! Every switch `JAXE_X` can also be given as `BUNT_X`. The names are made one at the door, so that nothing behind it
//! has to know both: in the environment at the start of the engine and of the launchers, and in Advanced switches when
//! they are read or saved. The source, the logs and every program that passes switches on keep `JAXE_X`.
//!
//! `launcher/src-tauri/src/lib.rs` takes this file too, and `Use-OwnNames` and `Get-UserSwitches` in
//! `release/jaxe.ps1` do the same.

const OWN: &str = "BUNT_";
const NAME: &str = "JAXE_";

/// The engine's name of a switch that is given as `BUNT_X`, in upper case. `None` for any other name.
pub fn engine_name(name: &str) -> Option<String> {
    let start = name.get(..OWN.len())?;
    let rest = &name[OWN.len()..];
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let is_own = start.eq_ignore_ascii_case(OWN) && !rest.is_empty() && rest.bytes().all(plain);
    is_own.then(|| format!("{NAME}{}", rest.to_ascii_uppercase()))
}

/// The changes that leave the environment `now` with the engine's names only: what to set, with its value, and what to
/// take out. A `JAXE_X` that is there wins, as every program that starts the engine says with it what this one start
/// should do. The third are the names of those whose `BUNT_X` says something else.
type Changes = (Vec<(String, String)>, Vec<String>, Vec<String>);

fn changes(now: &[(String, String)]) -> Changes {
    let (mut set, mut gone, mut unheard) = (vec![], vec![], vec![]);
    for (name, value) in now {
        let Some(known) = engine_name(name) else {
            continue;
        };
        gone.push(name.clone());
        if value.is_empty() {
            continue;
        }
        let other = now
            .iter()
            .find(|(name, value)| name.eq_ignore_ascii_case(&known) && !value.is_empty());
        match other {
            None => set.push((known, value.clone())),
            Some((_, given)) if given != value => unheard.push(name.clone()),
            Some(_) => {}
        }
    }
    (set, gone, unheard)
}

/// Gives the switches of the environment the engine's names. `BUNT_X` goes, or a program started from here, such as the
/// game after a restart from F10, would see the old value beside a newer `JAXE_X`. Returns the names that were not
/// heard, because `JAXE_X` says something else.
///
/// To be called first of all, while the program has one thread.
pub fn adopt() -> Vec<String> {
    let text = |part: std::ffi::OsString| part.into_string().ok();
    let now: Vec<_> = std::env::vars_os()
        .filter_map(|(name, value)| Some((text(name)?, text(value)?)))
        .collect();
    let (set, gone, unheard) = changes(&now);
    // SAFETY: nothing else reads or changes the environment yet.
    unsafe {
        for (name, value) in set {
            std::env::set_var(name, value);
        }
        for name in gone {
            std::env::remove_var(name);
        }
    }
    unheard
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `J_X` is short for the engine's name of X, which docs/runtime-switches.md would list.
    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        let own = |(name, value): &(&str, &str)| (name.replace("J_", NAME), (*value).to_owned());
        list.iter().map(own).collect()
    }

    #[test]
    fn a_switch_with_our_name_is_the_engines() {
        assert_eq!(engine_name("BUNT_VSYNC"), Some(format!("{NAME}VSYNC")));
        assert_eq!(engine_name("bunt_fps_1"), Some(format!("{NAME}FPS_1")));
        for other in [
            NAME, "BUNT_", "BUNT", "BUNT-X", "BUNT_A B", "XBUNT_A", "BUNT_é", "é", "",
        ] {
            assert_eq!(engine_name(other), None, "{other}");
        }
    }

    #[test]
    fn both_names_work_and_the_older_one_wins_where_they_differ() {
        let now = pairs(&[
            ("BUNT_A", "1"),
            ("J_B", "2"),
            ("Bunt_c", "3"),
            ("J_C", "4"),
            ("BUNT_D", "5"),
            ("jaxe_d", "5"),
            ("BUNT_E", "6"),
            // Windows calls a variable without a value none at all.
            ("J_E", ""),
            ("BUNT_F", ""),
            ("PATH", "x"),
        ]);
        let (set, gone, unheard) = changes(&now);
        assert_eq!(set, pairs(&[("J_A", "1"), ("J_E", "6")]));
        assert_eq!(gone, ["BUNT_A", "Bunt_c", "BUNT_D", "BUNT_E", "BUNT_F"]);
        assert_eq!(unheard, ["Bunt_c"]);
        // Without one of ours nothing changes.
        assert_eq!(
            changes(&pairs(&[("J_A", "1"), ("PATH", "x")])),
            Changes::default()
        );
    }
}
