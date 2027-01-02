//! What a start decides and leaves in made-up folders, as `tests/known/start-*.txt` have it. Those files were written
//! while the PowerShell launcher did the same in twins of these folders.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::cli::Options;
use crate::ctx::{Ctx, NoWindow};
use crate::files::TempDir;
use crate::hardware::{CpuLayout, Gen, Hardware};
use crate::install::Install;
use crate::launch::Run;
use crate::pairs::Pairs;
use crate::schema::schema;
use crate::settings::Settings;
use crate::testing;
use crate::{ini, saves};

mod engine;
mod history;
mod launch;
mod settings;

/// The same choices in every run, but no pattern in them.
struct Dice(u64);

impl Dice {
    fn next(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }

    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.next(of.len())]
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.next(100) < percent
    }
}

fn pairs(list: impl IntoIterator<Item = (impl ToString, impl ToString)>) -> Value {
    let list = list
        .into_iter()
        .map(|(k, v)| json!([k.to_string(), v.to_string()]));
    list.collect()
}

/// A file without its byte-order mark.
fn text(path: &Path) -> Option<String> {
    let text = ini::decode_text(&fs::read(path).ok()?);
    Some(text.trim_start_matches('\u{feff}').replace("\r\n", "\n"))
}

fn defaults(changes: &[(&str, &str)]) -> Settings {
    let mut settings = Settings::read(&ini::Document::decode(b""));
    for (key, value) in changes {
        settings.set(key, value);
    }
    settings
}

fn hardware(gpu: &str, generation: Gen, vram_gb: u32, ram_gb: u32) -> Hardware {
    Hardware {
        gpu: gpu.to_owned(),
        generation,
        vram_gb,
        ram_gb,
        cpu: "Test CPU".to_owned(),
        cpu_vendor: "TestVendor".to_owned(),
        threads: 16,
        cpu_layout: Some(CpuLayout {
            cores: 8,
            fast: 4,
            fast_threads: 8,
            classes: 2,
            ..CpuLayout::default()
        }),
        ..Hardware::default()
    }
}

/// An install with a game.
struct Place {
    dir: TempDir,
}

impl Place {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name).unwrap();
        let place = Self { dir };
        place.file("bunt/bunt.ini", "Theme=Red\r\n");
        place.file("bunt/bin/bunt-engine.exe", "engine lens_flare_intensity");
        place.file("game/Game.exe", "game");
        place.file(
            "game/MicrosoftGame.Config",
            r#"<Game><Executable Name="Game.exe"/><TitleId>AB12</TitleId></Game>"#,
        );
        place
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn file(&self, path: &str, content: &str) {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn ctx(&self, options: Options) -> Arc<Ctx> {
        let install = Install::new(self.at("bunt"), self.at("local"));
        let ctx = Ctx::new(install, options, Box::new(NoWindow));
        ctx.machine.set(hardware("Test GPU", Gen::Other, 16, 32));
        ctx.change(&[("GameDir", self.at("game").to_str().unwrap())])
            .unwrap();
        ctx
    }
}

/// The settings that are different now.
fn changed(before: &Settings, now: &Settings) -> Value {
    let now = now.iter().filter(|(key, value)| before.get(key) != *value);
    pairs(now)
}

/// Settings with the game of a place.
fn at_game(place: &Place, changes: &[(&str, &str)]) -> Settings {
    let mut settings = defaults(changes);
    settings.set("GameDir", place.at("game").to_str().unwrap());
    settings
}
