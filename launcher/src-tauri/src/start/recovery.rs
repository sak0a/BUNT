//! The last settings that worked, offered once after a start that failed, and calmer ones after the graphics card hung:
//! `Get-PlayRecovery`. Only for ordinary Play with the same engine, game, GPU and save profile.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::ctx::Ctx;
use crate::files;
use crate::hardware::Hardware;
use crate::launch::holds::{calm_rdna4, is_held};
use crate::settings::Settings;
use crate::ui::{Done, Ui};
use crate::{ini, saves, text, title};

use super::history;
use super::identity::{digest, game_file, is_hash, is_offered};
use super::linked::same;

const PICKS: [&str; 26] = [
    "Resolution",
    "Upscaler",
    "UpscaleQuality",
    "Taa",
    "FrameRate",
    "FrameGen",
    "AntiLag",
    "Window",
    "Hdr",
    "Ultrawide",
    "FsrVersion",
    "RayTracing",
    "RayLevel",
    "VSync",
    "StreamBudget",
    "Compile",
    "MemoryManagement",
    "Quality",
    "D_texture_detail",
    "D_texture_streaming_quality",
    "D_lod_scale",
    "D_reflection_quality",
    "D_full_size_glass",
    "D_full_size_water",
    "D_screen_lighting",
    "D_global_illumination_quality",
];
/// The file has a few short lines. A larger one is not ours.
const LARGEST: u64 = 16_384;

/// Seconds for which a hang is worth a question.
const DAY: i64 = 86_400;

type Picks = Map<String, Value>;

/// What a file says about the settings it belongs to.
enum Offer {
    /// They failed at the start. These worked before.
    Worked(Picks),
    /// The card hung with them: `Get-CalmSettings`.
    Calm(Settings),
}

/// What is known about these settings on this PC.
#[derive(Debug)]
pub struct Recovery {
    path: PathBuf,
    picks: Picks,
    good: Option<Picks>,
    /// The settings to start with instead, once the player agreed.
    pub retry: Option<Settings>,
}

/// `Get-PlayRecovery`. Asks when the last start with these settings failed and others worked before.
pub fn look(
    ctx: &Ctx,
    ui: &dyn Ui,
    settings: &Settings,
    hardware: &Hardware,
    engine: &Path,
    engine_hash: &str,
) -> Option<Recovery> {
    static OVERRIDES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)JAXE_(DATA_DIR|RECOVERY_SESSION)\s*=").expect("a valid pattern")
    });
    let (dir, title) = title::current(&ctx.install, settings)?;
    if title.id.is_empty()
        || !is_hash(engine_hash)
        || OVERRIDES.is_match(settings.get("Extra"))
        || settings.on("Multiplayer")
    {
        return None;
    }
    let [game, length, ticks] = game_file(&dir.join(&title.exe)).ok()?;
    let key = digest([
        "v1",
        &engine.to_string_lossy(),
        engine_hash,
        &game,
        &length,
        &ticks,
        &saves::data_root(ctx).to_string_lossy(),
        &title.id,
        &saves::account(ctx),
        &hardware.gpu,
        settings.get("Extra"),
    ]);
    let picks: Picks = PICKS
        .iter()
        .map(|key| (*key, settings.get(key)))
        .filter(|(key, value)| is_offered(settings, key, value))
        .map(|(key, value)| (key.to_owned(), value.into()))
        .collect();
    if picks.is_empty() {
        return None;
    }
    let mut found = Recovery {
        path: ctx.install.logs().join(format!("launcher/play-{key}.json")),
        picks,
        good: None,
        retry: None,
    };
    found.retry = match found.offer(settings) {
        Some(Offer::Worked(good)) if ui.confirm(vec![text!("msg.playRecovery")]) => {
            let mut copy = settings.clone();
            for (key, value) in &good {
                copy.set(key, value.as_str().unwrap_or_default());
            }
            Some(copy)
        }
        Some(Offer::Calm(calm)) if ui.confirm(vec![text!("msg.gpuRetry")]) => Some(calm),
        _ => None,
    };
    Some(found)
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| time.as_secs().cast_signed())
}

/// `Get-CalmSettings`: 30 FPS, no generated frames, and none of the trials that the player turned on in Advanced. What is
/// turned off there stays off. None where that is what is played already, where a frame rate or a generator in Advanced
/// would win over it, or with `JAXE_GPU_RECOVERY=0` there.
fn calm(settings: &Settings) -> Option<Settings> {
    const WINS: [&str; 4] = [
        "JAXE_FRAME_RATE",
        "JAXE_FRAME_GENERATION",
        "JAXE_FRAME_GENERATOR",
        "JAXE_XESS_FG",
    ];
    let is = |value: &str, list: &[&str]| list.iter().any(|own| own.eq_ignore_ascii_case(value));
    if !is_offered(settings, "FrameRate", "30") || !is_offered(settings, "FrameGen", "Off") {
        return None;
    }
    let (mut kept, mut trial) = (Vec::<Cow<str>>::new(), false);
    for entry in settings.get("Extra").split(';') {
        let (name, value) = entry.split_once('=').unwrap_or((entry, ""));
        let (name, value) = (name.trim(), value.trim());
        let is_off = is(name, &["JAXE_GPU_RECOVERY"]) && is(value, &["0", "off", "false", "no"]);
        if is_off || is(name, &WINS) {
            return None;
        }
        if !is_held(name) || is(value, &["", "0", "off"]) {
            kept.push(entry.into());
            continue;
        }
        let calm = is(name, &["JAXE_RDNA4"])
            .then(|| calm_rdna4(value))
            .flatten();
        match calm {
            Some(list) if list == value => kept.push(entry.into()),
            Some(list) => {
                trial = true;
                kept.push(format!("{name}={list}").into());
            }
            None => trial = true,
        }
    }
    let generated =
        !settings.is("FrameGen", "Off") || !is(settings.get("AmdNrFgMode"), &["", "Off"]);
    if !trial && !generated && settings.is("FrameRate", "30") {
        return None;
    }
    let mut copy = settings.clone();
    copy.set("FrameRate", "30");
    copy.set("FrameGen", "Off");
    copy.set("AmdNrFgMode", "Off");
    copy.set("Extra", &kept.join(";"));
    Some(copy)
}

impl Recovery {
    /// Reads the file, and returns the settings to offer.
    fn offer(&mut self, settings: &Settings) -> Option<Offer> {
        if fs::metadata(&self.path).ok()?.len() > LARGEST {
            return None;
        }
        let text = ini::decode_text(&fs::read(&self.path).ok()?);
        let prior: Value = serde_json::from_str(&text).ok()?;
        if !prior["HangUtc"].is_null() {
            return self.after_a_hang(settings, &prior).map(Offer::Calm);
        }
        let mut good = Picks::new();
        for key in self.picks.keys() {
            let value = prior["Good"][key.as_str()].as_str()?;
            if !is_offered(settings, key, value) {
                return None;
            }
            good.insert(key.clone(), value.into());
        }
        let other = |from: &Value| {
            let same =
                |(key, pick): (&String, &Value)| same(pick.as_str(), from[key.as_str()].as_str());
            !self.picks.iter().all(same)
        };
        let failed = &prior["Failed"];
        let changed = other(&prior["Good"]);
        let same_failure = !other(failed);
        self.good = Some(good.clone());
        if !failed.is_object() {
            return None;
        }
        // Used up before it is offered: a second failure cannot loop.
        self.save(None, None).ok()?;
        (changed && same_failure).then_some(Offer::Worked(good))
    }

    /// The card hung with the same settings, engine, game and card.
    fn after_a_hang(&mut self, settings: &Settings, prior: &Value) -> Option<Settings> {
        let known = |key: &String| {
            let value = prior["Good"][key.as_str()].as_str()?;
            is_offered(settings, key, value).then(|| (key.clone(), value.into()))
        };
        self.good = self.picks.keys().map(known).collect();
        // Used up before it is offered, also for a no.
        self.save(None, None).ok()?;
        let failed = |(key, pick): (&String, &Value)| {
            same(pick.as_str(), prior["Failed"][key.as_str()].as_str())
        };
        let age = now() - prior["HangUtc"].as_i64()?;
        if !self.picks.iter().all(failed) || !(0..=DAY).contains(&age) {
            return None;
        }
        calm(settings)
    }

    /// `Save-PlayRecovery`. `hang` is when the card hung, in seconds since 1970.
    fn save(&self, failed: Option<&Picks>, hang: Option<i64>) -> Done {
        let mut record = json!({ "Good": self.good, "Failed": failed });
        if let Some(hang) = hang {
            record["HangUtc"] = hang.into();
        }
        files::write_whole(&self.path, record.to_string().as_bytes())?;
        Ok(())
    }

    /// `Complete-PlayRecovery`: what a run's log says about its settings. `log` can be its start and its end, `proof` is
    /// what the rest had.
    pub fn complete(mut self, mut proof: Proof, log: &str, code: Option<i32>) {
        let Some(code) = code.filter(|_| self.retry.is_none()) else {
            return;
        };
        // The engine's own last words, with DXGI_ERROR_DEVICE_HUNG as the reason. First, because a session that hung is
        // no proof of its settings, however long it was played.
        static HUNG: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"(?im)^(?:jaxe: host GPU failure:|[0-9T:.-]+Z +ERROR jaxe_gpu::host:) [^\r\n]*?device removed: [^\r\n;]*?\b0x887A0006\b",
            )
            .expect("a valid pattern")
        });
        if code != 0 && HUNG.is_match(log) {
            let _ = self.save(Some(&self.picks), Some(now()));
            return;
        }
        proof.add(log);
        if proof.is_enough() {
            self.good = Some(self.picks.clone());
            let _ = self.save(None, None);
        } else if self.good.is_some()
            && code != 0
            && proof.times.is_empty()
            && log.contains("jaxe_gpu::session: boot stage=")
        {
            let _ = self.save(Some(&self.picks), None);
        }
    }
}

/// What a log says about settings that worked. As Tune: the first picture or one frame of loading is not enough. Each
/// time in the log counts once. Loading screens can draw as much as the world, so the engine has to have seen the player
/// in it too.
#[derive(Default)]
pub struct Proof {
    /// The player was in the world.
    world: bool,
    /// When a full picture was drawn, up to three of them.
    times: BTreeSet<String>,
}

impl Proof {
    /// Looks for it in the whole log, not only in its start and its end: the engine repeats that the player is in the
    /// world every half a minute, and a busy log has more than its end in that time. In a game that was played it comes
    /// early, and this stops there.
    pub fn read(log: &Path) -> io::Result<Self> {
        const MOST: u64 = 256 << 20;
        let mut log = BufReader::new(File::open(log)?).take(MOST);
        let (mut proof, mut line) = (Self::default(), vec![]);
        while !proof.is_enough() && log.read_until(b'\n', &mut line)? > 0 {
            // Few lines are worth a look.
            let has = |words: &[u8]| line.windows(words.len()).any(|part| part == words);
            if has(b" draws/frame") || has(b"play world confirmed") {
                proof.add(&history::plain(&String::from_utf8_lossy(&line)));
            }
            line.clear();
        }
        Ok(proof)
    }

    fn is_enough(&self) -> bool {
        self.world && self.times.len() >= 3
    }

    fn add(&mut self, log: &str) {
        // What the engine says with `JAXE_PLAY_ENTRY=1`.
        static WORLD: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?m)^[0-9T:.-]+Z +INFO jaxe_hle::benchfly: play world confirmed\r?$")
                .expect("a valid pattern")
        });
        static FRAMES: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"(?m)^([0-9T:.-]+Z) +INFO jaxe_gpu::host: [0-9.]+ fps, ([^\r\n]+?), ([0-9]{1,10}) draws/frame",
            )
            .expect("a valid pattern")
        });
        self.world |= WORLD.is_match(log);
        for frame in FRAMES.captures_iter(log) {
            if self.times.len() >= 3 {
                break;
            }
            let draws = frame[3].parse().unwrap_or(0_u64);
            if frame[2].chars().count() <= 768 && draws >= 1500 {
                self.times.insert(frame[1].to_owned());
            }
        }
    }
}
