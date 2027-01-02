//! The install this launcher belongs to, and where jaxe keeps things on this PC.

use std::fs;
use std::path::{Path, PathBuf};

use crate::settings::Settings;
use bunt_names::home;

/// Points a launcher outside an install at one, for development.
pub const ROOT_VARIABLE: &str = "JAXE_LAUNCHER_ROOT";
/// The version of a folder without `version.txt`.
const UNKNOWN_VERSION: &str = "2026.12.09.2";

pub struct Install {
    /// The folder with `BUNT.exe`, `jaxe.ini` and `bin`.
    pub root: PathBuf,
    /// `%LOCALAPPDATA%`.
    local: PathBuf,
}

impl Install {
    pub fn new(root: PathBuf, local: PathBuf) -> Self {
        Self { root, local }
    }

    /// `JAXE_LAUNCHER_ROOT` when it is set (and then nothing else), or the folder of the program, or else the nearest one
    /// above it that is an install or has the engine's repository.
    pub fn find() -> Option<Self> {
        if let Some(root) = std::env::var_os(ROOT_VARIABLE) {
            return Self::at(Path::new(&root));
        }
        Self::around(&std::env::current_exe().ok()?)
    }

    fn around(program: &Path) -> Option<Self> {
        let mut above = program.ancestors().skip(1);
        above.find_map(|dir| {
            let source = dir.join("release");
            let is_source =
                source.join("release-notes.md").is_file() && dir.join("crates").is_dir();
            Self::at(dir).or_else(|| is_source.then(|| Self::of(&source)))
        })
    }

    /// Any of these tells an install: an antivirus can take the engine, and nothing else has to have a version or settings.
    /// BUNT.exe alone, opened inside its ZIP, is none.
    fn at(dir: &Path) -> Option<Self> {
        let is_one = ["version.txt", "jaxe.ini", "bin/jaxe.exe"]
            .iter()
            .any(|name| dir.join(name).is_file());
        is_one.then(|| Self::of(dir))
    }

    fn of(dir: &Path) -> Self {
        // Outside Windows, where only development happens, the player's folders are kept inside the sample install.
        let local = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows));
        let local = local.map_or_else(|| dir.join("LocalAppData"), PathBuf::from);
        Self::new(dir.to_owned(), local)
    }

    pub fn ini(&self) -> PathBuf {
        self.root.join("jaxe.ini")
    }

    /// `$Bin`.
    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn bindings(&self) -> PathBuf {
        self.bin().join("bindings.ini")
    }

    /// `$ExeMain`.
    pub fn engine(&self) -> PathBuf {
        self.bin().join("jaxe.exe")
    }

    /// `$ExeRx6000`: the older engine for RX 6000 cards.
    pub fn rx6000_engine(&self) -> PathBuf {
        self.bin().join("jaxe-rx6000.exe")
    }

    pub fn has_rx6000_package(&self) -> bool {
        Self::rx6000_complete(&self.bin())
    }

    /// Check both downloaded and installed files. A version stamp alone can survive an interrupted copy.
    pub(crate) fn rx6000_complete(bin: &Path) -> bool {
        bin.join("jaxe-rx6000.exe").is_file()
            && fs::read_dir(bin.join("shader-replace-rx6000")).is_ok_and(|mut entries| {
                entries.any(|entry| {
                    entry.is_ok_and(|entry| {
                        let path = entry.path();
                        path.extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("dxil"))
                            && path.is_file()
                    })
                })
            })
    }

    /// The folder shared by every install of BUNT: `data`, `backups`, `save-identities`. Asked anew each time, as it is
    /// another one once `saves/home.rs` has made BUNT's own.
    pub fn shared(&self) -> PathBuf {
        home::home(&self.local)
    }

    /// `%LOCALAPPDATA%\BUNT`, whether it counts yet or not.
    pub fn own_home(&self) -> PathBuf {
        self.local.join(home::OWN)
    }

    pub fn has_own_home(&self) -> bool {
        home::is_made(&self.local)
    }

    /// The folder of Jaxe, `%LOCALAPPDATA%\jaxe`, which BUNT used before it had one of its own.
    pub fn former_home(&self) -> PathBuf {
        self.local.join(home::SHARED)
    }

    /// `%LOCALAPPDATA%`, for the folders of other programs.
    pub fn local(&self) -> &Path {
        &self.local
    }

    /// `$Cache`: the shared shader and pipeline cache, or the folder the player keeps it in.
    pub fn cache(&self, settings: &Settings) -> PathBuf {
        match settings.get("CacheDir") {
            "" => home::cache(&self.local),
            own => PathBuf::from(own),
        }
    }

    pub fn version(&self) -> String {
        match fs::read_to_string(self.root.join("version.txt")) {
            Ok(text) => match text.trim_start_matches('\u{feff}').trim() {
                "2026.12.09.1" => UNKNOWN_VERSION.to_owned(),
                version => version.to_owned(),
            },
            Err(_) => UNKNOWN_VERSION.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn an_install_is_found_around_the_program_by_any_of_its_files() {
        let t = testing::ctx("install-find");
        let found = |program: &str| {
            let found = Install::around(&t.dir().join(program));
            found.map(|install| install.root.strip_prefix(t.dir()).unwrap().to_owned())
        };
        for file in ["version.txt", "jaxe.ini", "bin/jaxe.exe"] {
            let other = file.replace(['.', '/'], "-");
            t.file(&format!("{other}/{file}"), "");
            assert_eq!(
                found(&format!("{other}/BUNT.exe")),
                Some(other.into()),
                "{file}"
            );
        }
        // Opened inside the ZIP: Windows unpacks the program alone.
        assert_eq!(found("zip/BUNT.exe"), None);
        t.file("source/release/release-notes.md", "");
        assert_eq!(
            found("source/launcher/target/debug/BUNT.exe"),
            None,
            "somebody else's"
        );
        t.file("source/crates/x.rs", "");
        let source = found("source/launcher/target/debug/BUNT.exe");
        assert_eq!(source, Some("source/release".into()));
    }
}
