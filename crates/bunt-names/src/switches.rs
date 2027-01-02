//! Switches that somebody still gives under their old names: in a script or in the environment of Windows, in Advanced
//! switches saved by an earlier version, in a setup from a friend. They get today's names at the door, so that nothing
//! behind it has to know both.

use std::borrow::Cow;

const OLD: &str = crate::old_text!(b"BUNT_");
const NEW: &str = "BUNT_";
/// What mods of other people look for in the environment. SumoNoir Achievements finds the saves by it.
const FOR_MODS: [&str; 1] = ["DATA_DIR"];

/// Today's name of a switch under its old one, in upper case. `None` for any other name.
pub fn renamed(name: &str) -> Option<String> {
    let (start, rest) = name.split_at_checked(OLD.len())?;
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let is_old = start.eq_ignore_ascii_case(OLD) && !rest.is_empty() && rest.bytes().all(is_plain);
    is_old.then(|| format!("{NEW}{}", rest.to_ascii_uppercase()))
}

/// A text with switches in it, such as a settings file, with their names of today. Paths and other words stay.
pub fn in_text(text: &str) -> Cow<'_, str> {
    if !text.to_ascii_uppercase().contains(OLD) {
        return Cow::Borrowed(text);
    }
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(is_word) {
        let (before, word) = rest.split_at(start);
        let (word, after) = word.split_at(word.find(|c| !is_word(c)).unwrap_or(word.len()));
        out.push_str(before);
        // In a folder's name it is no switch.
        match renamed(word).filter(|_| !before.ends_with(['\\', '/'])) {
            Some(name) => out.push_str(&name),
            None => out.push_str(word),
        }
        rest = after;
    }
    Cow::Owned(out + rest)
}

/// What to set, with its value, and what to take out, so that the environment `now` has today's names only. Today's name
/// counts where both are there: what starts the game says with it what this one start should do. The third are the names
/// whose value was not heard for that.
type Changes = (Vec<(String, String)>, Vec<String>, Vec<String>);

fn changes(now: &[(String, String)]) -> Changes {
    let (mut set, mut gone, mut unheard) = (vec![], vec![], vec![]);
    for (name, value) in now {
        let Some(new) = renamed(name) else { continue };
        gone.push(name.clone());
        // Windows calls a variable without a value none at all.
        if value.is_empty() {
            continue;
        }
        let other = now
            .iter()
            .find(|(name, value)| name.eq_ignore_ascii_case(&new) && !value.is_empty());
        match other {
            None if new == "BUNT_LOG" => {
                set.push((new, value.replace(crate::old_text!(b"bunt"), "bunt")))
            }
            None => set.push((new, value.clone())),
            Some((_, given)) if given != value => unheard.push(name.clone()),
            Some(_) => {}
        }
    }
    (set, gone, unheard)
}

fn environment() -> Vec<(String, String)> {
    let text = |part: std::ffi::OsString| part.into_string().ok();
    std::env::vars_os()
        .filter_map(|(name, value)| Some((text(name)?, text(value)?)))
        .collect()
}

/// Gives the switches of the environment today's names. The old ones go, or a program started from here, such as the
/// game after a restart from F10, would take one up again that was meant to be off. Returns the names that were not heard.
///
/// To be called first of all, while the program has one thread.
pub fn adopt() -> Vec<String> {
    let (set, gone, unheard) = changes(&environment());
    // SAFETY: nothing else reads or changes the environment yet.
    unsafe {
        for name in gone {
            std::env::remove_var(name);
        }
        for (name, value) in set {
            std::env::set_var(name, value);
        }
    }
    unheard
}

/// Says to mods in this process, under the old name, what they look for. After [`adopt`], and as early.
pub fn tell_mods() {
    for name in FOR_MODS {
        if let Some(value) = std::env::var_os(format!("{NEW}{name}")) {
            // SAFETY: as for `adopt`.
            unsafe { std::env::set_var(format!("{OLD}{name}"), value) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn a_switch_under_its_old_name_is_the_one_of_today() {
        assert_eq!(renamed("JAXE_VSYNC").as_deref(), Some("BUNT_VSYNC"));
        assert_eq!(renamed("jaxe_fps_1").as_deref(), Some("BUNT_FPS_1"));
        for other in [
            "BUNT_VSYNC",
            "JAXE_",
            "JAXE",
            "JAXE-X",
            "JAXE_A B",
            "XJAXE_A",
            "JAXE_é",
            "é",
            "ééé",
            "",
        ] {
            assert_eq!(renamed(other), None, "{other}");
        }
    }

    #[test]
    fn both_names_work_and_the_one_of_today_counts_where_they_differ() {
        let now = pairs(&[
            ("JAXE_A", "1"),
            ("BUNT_B", "2"),
            ("Jaxe_c", "3"),
            ("BUNT_C", "4"),
            ("JAXE_D", "5"),
            ("bunt_d", "5"),
            ("JAXE_E", "6"),
            ("BUNT_E", ""),
            ("JAXE_F", ""),
            ("JAXE_LOG", "info,jaxe_gpu=debug"),
            ("PATH", r"C:\jaxe"),
        ]);
        let (set, gone, unheard) = changes(&now);
        assert_eq!(
            set,
            pairs(&[
                ("BUNT_A", "1"),
                ("BUNT_E", "6"),
                ("BUNT_LOG", "info,bunt_gpu=debug")
            ])
        );
        assert_eq!(
            gone,
            ["JAXE_A", "Jaxe_c", "JAXE_D", "JAXE_E", "JAXE_F", "JAXE_LOG"]
        );
        assert_eq!(unheard, ["Jaxe_c"]);
        assert_eq!(
            changes(&pairs(&[("BUNT_A", "1"), ("PATH", "x")])),
            Changes::default()
        );
    }

    #[test]
    fn saved_switches_get_todays_names_and_paths_stay() {
        let text = "CacheDir=D:\\JAXE_old\\jaxe\r\nExtra=JAXE_VSYNC=0 jaxe_fps=60;BUNT_X=1\r\nMY_JAXE_X=1\r\n";
        let new = "CacheDir=D:\\JAXE_old\\jaxe\r\nExtra=BUNT_VSYNC=0 BUNT_FPS=60;BUNT_X=1\r\nMY_JAXE_X=1\r\n";
        assert_eq!(in_text(text), new);
        assert_eq!(in_text(new), new);
        assert!(matches!(in_text("Quality=High\r\n"), Cow::Borrowed(_)));
    }

    /// In a process of its own, as the environment is everybody's.
    #[test]
    fn the_environment_is_changed_once_and_mods_find_the_folder() {
        const CHILD: &str = "BUNT_NAMES_TEST";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "switches::tests::the_environment_is_changed_once_and_mods_find_the_folder",
                ])
                .env(CHILD, "1")
                .env("JAXE_DATA_DIR", "somewhere")
                .env("JAXE_VSYNC", "0")
                .env("BUNT_FPS", "60")
                .env("JAXE_FPS", "30")
                .status();
            assert!(status.unwrap().success());
            return;
        }
        assert_eq!(adopt(), ["JAXE_FPS"]);
        let of = |name| std::env::var(name).ok();
        assert_eq!(of("BUNT_DATA_DIR").as_deref(), Some("somewhere"));
        assert_eq!(
            (of("BUNT_VSYNC").as_deref(), of("BUNT_FPS").as_deref()),
            (Some("0"), Some("60"))
        );
        assert_eq!(
            (of("JAXE_DATA_DIR"), of("JAXE_VSYNC"), of("JAXE_FPS")),
            (None, None, None)
        );
        tell_mods();
        assert_eq!(of("JAXE_DATA_DIR").as_deref(), Some("somewhere"));
        // The next program from here hears nothing new by it.
        assert!(adopt().is_empty());
    }
}
