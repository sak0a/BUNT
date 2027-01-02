//! `Start-Compile`: prepares the known pipelines on disk, with the same settings and cache as Play.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use regex::Regex;

use super::cache::initialize_cache;
use crate::ctx::Ctx;
use crate::files;
use crate::hardware::Hardware;
use crate::launch::{self, Run};
use crate::process;
use crate::reports;
use crate::saves;
use crate::settings::Settings;
use crate::start;
use crate::text;
use crate::text::Text;
use crate::title;
use crate::transfer::plain;
use crate::ui::{Done, Kind, Stop, Ui};

/// The engine's exit code when it knows no shaders yet.
const NOTHING_YET: i32 = 3;
/// Has the engine create every pipeline it lists. The player's own word wins.
const EVERY: &str = "BUNT_PRECOMPILE_ALL";
/// How much of a log is looked at for what went wrong.
const TAIL: u64 = 1 << 20;

static RUNNING: Mutex<Option<u32>> = Mutex::new(None);

/// Whether the shader compiler this launcher started is running, so nobody takes it for the game: `$compilePid`.
pub fn compiling() -> Option<u32> {
    *RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Start-Compile`: prepares the shaders the engine knows, with progress.
pub fn compile(ctx: &Arc<Ctx>, ui: &dyn Ui) -> Done {
    compile_for(ctx, ui, false)
}

/// With `every` also those whose pipeline is on disk already: a new driver refuses it. (With AMD's driver the engine
/// does so by itself.)
pub fn compile_for(ctx: &Arc<Ctx>, ui: &dyn Ui, every: bool) -> Done {
    compile_with(ctx, ui, every, Command::spawn)
}

fn compile_with(
    ctx: &Arc<Ctx>,
    ui: &dyn Ui,
    every: bool,
    spawn: impl FnOnce(&mut Command) -> io::Result<Child>,
) -> Done {
    if !super::idle() {
        return Err(text!("shaders.closeGame").into());
    }
    let settings = ctx.settings();
    let hardware = ctx.machine.for_rules(&settings);
    start::check_engine(ctx, ui)?;
    let engine = ctx.install.engine();
    if !engine.is_file() {
        return Err(text!("shaders.noEngine", &engine.display()).into());
    }
    finish_update(&engine)?;
    initialize_cache(ctx, ui)?;
    ui.step(text!("ui.compileTitle"), None);
    let mut command = command(ctx, &hardware, &settings, &engine);
    if every && command.get_envs().all(|(name, _)| name != EVERY) {
        command.env(EVERY, "1");
    }
    let logs = match Logs::new(ctx, &engine) {
        Ok(logs) => Some(logs),
        // A read-only log folder should still allow compilation in the console.
        Err(_) => {
            ui.say(Kind::Warning, vec![text!("shaders.noLog")]);
            None
        }
    };
    let code = run(ctx, ui, command, logs.as_ref(), spawn)?;
    if let (Some(logs), Some(code)) = (&logs, code) {
        logs.finish(code);
    }
    match code {
        // The launcher closes; the compiler goes on alone.
        None => Err(Stop::Cancelled),
        Some(0) => {
            super::history::prepared(ctx, &settings);
            ui.say(Kind::Info, vec![text!("msg.shaderReady")]);
            Ok(())
        }
        Some(NOTHING_YET) => {
            ui.say(Kind::Info, vec![text!("msg.shaderEmpty")]);
            Ok(())
        }
        Some(code) => {
            let mut lines = vec![text!("shaders.stopped", &code)];
            lines.extend(why(logs.as_ref(), code));
            Err(Stop::Failed(lines))
        }
    }
}

/// An update puts a new engine beside one that was in use.
fn finish_update(engine: &Path) -> Done {
    let mut new = engine.as_os_str().to_owned();
    new.push(".new");
    if !Path::new(&new).exists() {
        return Ok(());
    }
    match files::patiently(|| fs::rename(&new, engine)) {
        // The check of the graphics card runs this engine for a moment.
        Err(e) if files::is_busy(&e) => Err(text!("msg.waitGpuUpdate").into()),
        result => Ok(result?),
    }
}

/// The compiler with the game's own switches (the AMD crash fix's change the translated shaders): without them, every
/// pipeline was made again at the next game start on RX 6000 cards (Auto turns the fix on there).
fn command(ctx: &Ctx, hardware: &Hardware, settings: &Settings, engine: &Path) -> Command {
    let root = &ctx.install.root;
    let mut command = process::hidden(engine);
    command
        .arg("precompile")
        .current_dir(root)
        .stdin(Stdio::null());
    // Switches of whatever started the launcher are not the player's.
    for (name, _) in std::env::vars_os() {
        let is_switch = name.to_string_lossy().get(..5).map(str::to_uppercase);
        if is_switch.as_deref() == Some("BUNT_") {
            command.env_remove(name);
        }
    }
    let plan = launch::plan(ctx, hardware, settings, Run::Preview, None);
    command.envs(plan.env.iter());
    let game = title::current(&ctx.install, settings)
        .map_or_else(|| PathBuf::from(settings.get("GameDir")), |(dir, _)| dir);
    command
        .env("BUNT_LAUNCHER_DIR", root)
        // Read again: an old install's cache on another drive may just have become the one to use.
        .env("BUNT_CACHE_DIR", ctx.install.cache(&ctx.settings()))
        .env("BUNT_DATA_DIR", saves::data_root(ctx))
        .env("BUNT_GAME_DIR", game);
    // Nobody plays meanwhile, so the few threads that the processor's profile leaves for play are no limit here. How many
    // the player chose is.
    if !launch::has_own_compilers(settings) {
        command.env("BUNT_PRELOAD_THREADS_HELD", "auto");
    }
    command
}

/// Starts the compiler and follows it. `None` when the launcher closes before it is done.
fn run(
    ctx: &Ctx,
    ui: &dyn Ui,
    mut command: Command,
    logs: Option<&Logs>,
    spawn: impl FnOnce(&mut Command) -> io::Result<Child>,
) -> Done<Option<i32>> {
    match logs {
        Some(logs) => {
            command.stdout(File::create(logs.path("log"))?);
            command.stderr(File::create(logs.path("err"))?);
        }
        None => in_console(&mut command),
    }
    #[cfg(windows)]
    const CANCELLED_HRESULT: i32 = 0x8007_04C7_u32 as i32;
    let mut child = match spawn(&mut command) {
        Ok(child) => child,
        #[cfg(windows)]
        Err(error) if matches!(error.raw_os_error(), Some(1223 | CANCELLED_HRESULT)) => {
            ui.say(Kind::Info, vec![text!("msg.compileCanceled")]);
            return Err(Stop::Cancelled);
        }
        Err(error) => return Err(text!("shaders.notStarted", &error).into()),
    };
    let _running = Running::new(child.id());
    let log = logs.map(|logs| logs.path("log"));
    let mut told = String::new();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status.code().unwrap_or(-1)));
        }
        if ctx.jobs.closing() {
            return Ok(None);
        }
        if ui.cancelled() {
            // What it made so far is complete on disk: it names each file when it is whole.
            stop(&mut child);
            return Err(Stop::Cancelled);
        }
        let line = log.as_deref().and_then(last_line).filter(|l| *l != told);
        if let Some(line) = line {
            if let Some((text, part)) = progress(&line) {
                ui.step(text, part);
            }
            told = line;
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// `$compilePid`, for as long as this exists.
struct Running;

impl Running {
    fn new(id: u32) -> Self {
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) = Some(id);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(windows)]
fn in_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    // CREATE_NEW_CONSOLE, in place of the flag that hides one.
    command.creation_flags(0x0000_0010).stdin(Stdio::inherit());
}

#[cfg(not(windows))]
fn in_console(_: &mut Command) {}

fn last_line(log: &Path) -> Option<String> {
    let text = read_end(log, 8192).ok()?;
    let last = text.trim_end().rsplit('\n').next()?;
    Some(last.trim_end().to_owned())
}

/// What the compiler says about its progress in the last line of its log, and how far that is.
fn progress(line: &str) -> Option<(Text, Option<f64>)> {
    static FINAL: OnceLock<[Regex; 2]> = OnceLock::new();
    // A run with a full cache can write the final count and the summary between two looks. The caches are written after
    // the count, so the compiler still runs with either.
    let [summary, count] = FINAL.get_or_init(|| {
        [
            r"^done: \d+ pipeline jobs processed in [\d.]+s including cache writes$",
            r"^precompile: [^|]+ (\d+) / (\d+)\s+100% in [\d.]+s$",
        ]
        .map(|pattern| Regex::new(pattern).expect("a valid pattern"))
    });
    let counted = count.captures(line).is_some_and(|c| c[1] == c[2]);
    if counted || summary.is_match(line) {
        return Some((text!("msg.compileFinishing"), Some(1.0)));
    }
    let line = line.strip_prefix("precompile: ")?.trim();
    if let Some(new) = first_time(line) {
        return Some(new);
    }
    (!line.is_empty()).then(|| (plain(line.as_bytes()), part(line)))
}

/// A preparation before the game ever ran: what the first drive needs, then the rest, each with its share and the time
/// left (`ahead::console` in the engine).
fn first_time(line: &str) -> Option<(Text, Option<f64>)> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"^(first drive|ready to play, the rest) (\d{1,3})%(?:, (\d{1,6}) s left)?")
            .expect("a valid pattern")
    });
    if line == "reading the game's shaders" {
        return Some((text!("shaders.reading"), None));
    }
    let found = pattern.captures(line)?;
    let percent = &found[2];
    let minutes = found.get(3).and_then(|s| s.as_str().parse::<u32>().ok());
    let minutes = minutes.map(|s| s.div_ceil(60).max(1));
    let text = match (&found[1] == "first drive", minutes) {
        (true, None) => text!("shaders.drive", &percent),
        (true, Some(left)) => text!("shaders.driveLeft", &percent, &left),
        (false, None) => text!("shaders.rest", &percent),
        (false, Some(left)) => text!("shaders.restLeft", &percent, &left),
    };
    Some((
        text,
        percent.parse::<f64>().ok().map(|p| (p / 100.0).min(1.0)),
    ))
}

/// How far that is: its first "3 / 12".
fn part(line: &str) -> Option<f64> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| Regex::new(r"(\d+) / (\d+)").expect("a valid pattern"));
    let found = pattern.captures(line)?;
    let (done, all): (f64, f64) = (found[1].parse().ok()?, found[2].parse().ok()?);
    (all > 0.0).then(|| (done / all).min(1.0))
}

/// The end of a file, from the start of a character.
fn read_end(path: &Path, most: u64) -> io::Result<String> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(most)))?;
    let mut bytes = vec![];
    file.take(most).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The files of one attempt in `logs\compile`: `.log`, `.err`, and `.txt` for how it ended.
struct Logs {
    prefix: PathBuf,
    /// The identity of this attempt, even if the player updates before saving the logs.
    about: String,
}

impl Logs {
    fn new(ctx: &Ctx, engine: &Path) -> io::Result<Self> {
        let folder = ctx.install.logs().join("compile");
        fs::create_dir_all(&folder)?;
        let stamp = chrono::Local::now().format("precompile-%Y%m%d-%H%M%S-%3f");
        let started = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.6f0Z");
        let version = ctx.install.version();
        let version = if is_version(&version) {
            &version
        } else {
            "unknown"
        };
        let hash = files::sha256(engine).unwrap_or_else(|_| "unknown".to_owned());
        let logs = Self {
            prefix: folder.join(stamp.to_string()),
            about: format!(
                "started_utc={started}\r\nlauncher_version={version}\r\nengine_sha256={hash}\r\n"
            ),
        };
        // Made now: a folder that takes no file shows here, while the console can still be used.
        File::create_new(logs.path("log"))?;
        Ok(logs)
    }

    fn path(&self, extension: &str) -> PathBuf {
        let mut path = self.prefix.as_os_str().to_owned();
        path.push(".");
        path.push(extension);
        path.into()
    }

    fn finish(&self, code: i32) {
        let text = format!("exit_code={code}\r\n{}", self.about);
        // Only for bug reports; the compile itself is done.
        let _ = files::write_whole(&self.path("txt"), text.as_bytes());
    }
}

/// `^\d+(?:\.\d+){1,3}$`
fn is_version(text: &str) -> bool {
    let parts: Vec<_> = text.split('.').collect();
    let is_number = |p: &&str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    (2..=4).contains(&parts.len()) && parts.iter().all(is_number)
}

/// What the exit code or the log says about an error, or what to do when they say nothing.
fn why(logs: Option<&Logs>, code: i32) -> Vec<Text> {
    let read = |logs: &Logs| {
        let path = logs.path("err");
        let tail = read_end(&path, TAIL).ok()?;
        let commit = commit_part(&path, &tail);
        Some((tail, commit))
    };
    let (tail, commit) = logs.and_then(read).unwrap_or_default();
    let found = reports::diagnosis(&tail, &commit, Some(code));
    if found.is_empty() {
        return vec![text!("shaders.saveLogs")];
    }
    found
}

/// `Read-CrashRunTail`'s `$commitPrefix`: the start of a long log that ends in a failed memory allocation, up to its
/// last whole line, and never what `tail` has already.
fn commit_part(path: &Path, tail: &str) -> String {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"(?im)^[ \t]*memory allocation of [0-9]{1,20} bytes failed[ \t]*\r?$")
            .expect("a valid pattern")
    });
    let read = || -> io::Result<String> {
        let file = File::open(path)?;
        let before = file.metadata()?.len().saturating_sub(TAIL);
        let mut bytes = vec![];
        file.take(before.min(TAIL)).read_to_end(&mut bytes)?;
        if before > TAIL {
            let end = bytes
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |at| at + 1);
            bytes.truncate(end);
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    match pattern.is_match(tail) {
        true => read().unwrap_or_default(),
        false => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;
    use crate::ui::Script;

    #[test]
    fn progress_is_the_last_line_of_the_compiler() {
        let t = testing::ctx("compile-progress");
        let log = |text: &str| {
            let (text, part) = progress(&last_line(&t.file("x.log", text))?)?;
            Some((text.english(), part))
        };
        let line = "Preparing shaders 1 / 4  25% | Preparing pipelines 0 / 9  0% | 8 workers";
        assert_eq!(
            log(&format!("start\nprecompile: old\nprecompile: {line}\r\n")).unwrap(),
            (line.to_owned(), Some(0.25))
        );
        assert_eq!(part(line), Some(0.25));
        assert_eq!(part("Loading"), None);
        assert_eq!(part("0 / 0"), None);
        assert_eq!(part("9 / 3"), Some(1.0));
        assert_eq!(log("precompile: 1 / 4\nsome warning\n"), None);
        assert_eq!(log(""), None);
        let long = format!("{}\nprecompile: 3 / 4\n", "é".repeat(9000));
        assert_eq!(log(&long).unwrap(), ("3 / 4".to_owned(), Some(0.75)));
    }

    /// As the engine's `ahead::console` writes them.
    #[test]
    fn a_first_preparation_says_when_the_player_can_play_and_how_long_it_takes() {
        let said = |line: &str| {
            let (text, part) = progress(&format!(
                "precompile: {line} | 16 workers, driver calls 8/8"
            ))?;
            Some((text.english(), part))
        };
        for (line, text, part) in [
            ("first drive 0%", text!("shaders.drive", &"0"), 0.0),
            (
                "first drive 12%, 121 s left",
                text!("shaders.driveLeft", &"12", &3),
                0.12,
            ),
            (
                "first drive 99%, 0 s left",
                text!("shaders.driveLeft", &"99", &1),
                0.99,
            ),
            (
                "ready to play, the rest 20%",
                text!("shaders.rest", &"20"),
                0.2,
            ),
            (
                "ready to play, the rest 21%, 600 s left",
                text!("shaders.restLeft", &"21", &10),
                0.21,
            ),
        ] {
            assert_eq!(said(line), Some((text.english(), Some(part))), "{line}");
        }
        let (reading, part) = progress("precompile: reading the game's shaders").unwrap();
        assert_eq!(
            (reading.english(), part),
            (text!("shaders.reading").english(), None)
        );
        // The control: any other line is shown as it is.
        assert_eq!(said("3 / 12").unwrap().1, Some(0.25));
        assert!(
            said("last drive 12%")
                .unwrap()
                .0
                .starts_with("last drive 12%")
        );
    }

    #[test]
    fn radv_files_beside_the_engine_stop_the_compiler_too() {
        let t = testing::ctx("compile-radv");
        t.file("bunt/bin/bunt-engine.exe", "engine");
        t.file("bunt/bin/d3d12.dll", "somebody's");
        let begins = |ui: &Script| {
            let mut asked = false;
            let result = compile_with(&t.ctx, ui, false, |_| {
                asked = true;
                Err(io::ErrorKind::Other.into())
            });
            (asked, result)
        };
        assert!(
            begins(&Script::default()).0,
            "one of them alone can be something else"
        );
        t.file("bunt/bin/vulkan_radeon.dll", "somebody's");
        let (asked, result) = begins(&Script::default());
        assert!(
            !asked && matches!(result, Err(Stop::Failed(_))),
            "{result:?}"
        );
    }

    #[test]
    fn the_bar_is_full_while_the_compiler_writes_its_caches() {
        let end = Some((text!("msg.compileFinishing"), Some(1.0)));
        let counted = "precompile: Preparing pipelines 26 / 26  100% in 3.4s";
        let summary = "done: 26 pipeline jobs processed in 3.9s including cache writes";
        assert_eq!(progress(counted), end);
        assert_eq!(progress(summary), end);
        // A phase before the last one, the saving after it and other lines are no end.
        for (line, part) in [
            ("Preparing shaders 4 / 4 100% | 8 workers", Some(1.0)),
            ("Preparing pipelines 2 / 26 100% in 3.4s", Some(2.0 / 26.0)),
            ("saving pipeline cache (3 entries remaining)", None),
        ] {
            let told = Some((plain(line.as_bytes()), part));
            assert_eq!(progress(&format!("precompile: {line}")), told);
        }
        for other in [
            "done: 26 pipeline jobs processed in 3.9s",
            "done: 26 pipeline jobs processed in 3.9s including cache writes ",
            "a done: 1 pipeline jobs processed in 1s including cache writes",
        ] {
            assert_eq!(progress(other), None, "{other}");
        }
        // The texts are the engine's own.
        for (file, text) in [
            (
                "apps/bunt-engine/src/main.rs",
                r#""done: {n} pipeline jobs processed in {:.1}s including cache writes""#,
            ),
            (
                "crates/bunt-gpu/src/pipeline/make.rs",
                r#""precompile: {} {} in {:.1}s""#,
            ),
        ] {
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let source = fs::read_to_string(source.join(file)).unwrap();
            assert!(source.contains(text), "{file}");
        }
    }

    #[test]
    fn the_start_of_a_long_log_is_only_read_for_a_failed_allocation() {
        let t = testing::ctx("compile-commit");
        let failed = "memory allocation of 4096 bytes failed\n";
        let start = "commit 1\n".repeat(150_000);
        let log = t.file(
            "x.err",
            format!("{start}{}\n{failed}", "x".repeat(TAIL as usize)),
        );
        let tail = read_end(&log, TAIL).unwrap();
        let part = commit_part(&log, &tail);
        assert!(part.starts_with("commit 1\n") && part.ends_with("commit 1\n"));
        assert!(part.len() as u64 <= TAIL);
        assert_eq!(commit_part(&log, "nothing of the kind"), "");
        let short = t.file("y.err", failed);
        assert_eq!(commit_part(&short, failed), "");
    }

    #[cfg(windows)]
    #[test]
    fn download_marker_and_cancellation_survive_a_refused_compiler_start() {
        use crate::ui::Script;
        let t = testing::ctx("marked-compiler");
        let engine = t.file("bunt/bin/bunt-engine.exe", "inert");
        testing::marker::mark(&engine);
        for code in [5, 1223, 0x8007_04c7_u32 as i32] {
            let ui = Script::default();
            let mut attempted = false;
            let result = compile_with(&t.ctx, &ui, false, |command| {
                attempted = true;
                assert_eq!(command.get_program(), engine);
                assert_eq!(command.get_args().next().unwrap(), "precompile");
                Err(io::Error::from_raw_os_error(code))
            });
            assert!(attempted);
            testing::marker::check(&engine);
            if code == 5 {
                let Err(Stop::Failed(lines)) = result else {
                    panic!("expected access error")
                };
                assert_eq!(lines[0].key, "shaders.notStarted");
                assert!(ui.told().is_empty());
            } else {
                assert_eq!(result, Err(Stop::Cancelled));
                assert_eq!(
                    ui.told(),
                    ["Shader compilation was canceled. The compiler did not start."]
                );
            }
        }
    }

    mod with_an_engine {
        use std::sync::atomic::Ordering;
        use std::time::Instant;

        use super::*;
        use crate::hardware::CpuLayout;
        use crate::testing::Test;
        use crate::ui::Script;

        /// The variables and arguments go to a file beside the engine.
        #[cfg(unix)]
        fn engine(script: &str, _: &str) -> Vec<u8> {
            const REMEMBER: &str =
                "env | grep -E '^(BUNT_|SAMPLE)' | sort > \"$0.env\"; echo \"$*\" >> \"$0.env\"";
            format!("#!/bin/sh\n{REMEMBER}\n{script}\n").into()
        }

        #[cfg(windows)]
        fn engine(_: &str, source: &str) -> Vec<u8> {
            testing::compiled(&format!(
                r#"using System;
                using System.IO;
                using System.Linq;
                class Program {{
                    static int Main(string[] a) {{
                        var own = System.Reflection.Assembly.GetExecutingAssembly().Location;
                        var all = Environment.GetEnvironmentVariables();
                        var ours = all.Keys.Cast<string>().Where(k => k.StartsWith("BUNT_") || k.StartsWith("SAMPLE"));
                        var lines = ours.Select(k => k + "=" + all[k]).ToList();
                        lines.Add(string.Join(" ", a));
                        File.WriteAllLines(own + ".env", lines);
                        {source}
                        return 0;
                    }}
                }}"#
            ))
        }

        /// An install whose engine does this: a shell script, and C# for Windows.
        fn install(name: &str, script: &str, source: &str) -> Test {
            let t = testing::ctx(name);
            t.file("bunt/bin/bunt-engine.exe", engine(script, source));
            #[cfg(unix)]
            testing::set_mode(&t.ctx.install.engine(), 0o755);
            t
        }

        fn logs(t: &Test, extension: &str) -> Vec<String> {
            let entries = fs::read_dir(t.ctx.install.logs().join("compile"));
            entries
                .into_iter()
                .flatten()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == extension))
                .map(|p| fs::read_to_string(p).unwrap())
                .collect()
        }

        #[test]
        fn it_runs_on_the_install_and_records_how_it_ended() {
            let t = install(
                "compile-done",
                "echo 'precompile: 1 / 1'; echo problem >&2",
                r#"Console.WriteLine("precompile: 1 / 1"); Console.Error.WriteLine("problem");"#,
            );
            t.file("bunt/version.txt", "2026.12.24.1");
            t.file("bunt/bin/bunt-engine.exe.new", "");
            fs::copy(
                t.ctx.install.engine(),
                t.dir().join("bunt/bin/bunt-engine.exe.new"),
            )
            .unwrap();
            fs::write(
                t.ctx.install.engine(),
                engine("exit 9", "Environment.Exit(9);"),
            )
            .unwrap();
            let ui = Script::default();
            compile(&t.ctx, &ui).unwrap();
            assert_eq!(ui.told(), [text!("msg.shaderReady").english()]);
            assert!(!t.dir().join("bunt/bin/bunt-engine.exe.new").exists());

            let env = fs::read_to_string(t.dir().join("bunt/bin/bunt-engine.exe.env")).unwrap();
            let shared = t.ctx.install.shared();
            for line in [
                format!("BUNT_LAUNCHER_DIR={}", t.ctx.install.root.display()),
                format!("BUNT_CACHE_DIR={}", shared.join("cache").display()),
                format!("BUNT_DATA_DIR={}", shared.join("data").display()),
                "precompile".to_owned(),
            ] {
                assert!(env.lines().any(|l| l == line), "{line} in {env}");
            }
            let end = if cfg!(windows) { "\r\n" } else { "\n" };
            assert_eq!(logs(&t, "log"), [format!("precompile: 1 / 1{end}")]);
            assert_eq!(logs(&t, "err"), [format!("problem{end}")]);
            let record = &logs(&t, "txt")[0];
            let hash = files::sha256(&t.ctx.install.engine()).unwrap();
            assert!(
                record.starts_with("exit_code=0\r\nstarted_utc=20"),
                "{record}"
            );
            assert!(
                record.contains("Z\r\nlauncher_version=2026.12.24.1\r\n"),
                "{record}"
            );
            assert!(
                record.ends_with(&format!("engine_sha256={hash}\r\n")),
                "{record}"
            );
            assert_eq!(compiling(), None);
        }

        /// On a Ryzen of 8 cores and 16 threads Play asks for 5 compilers, and Compile Shaders did too.
        #[test]
        fn the_few_compilers_of_play_are_no_limit_unless_the_player_chose_them() {
            let t = install("compile-threads", "", "");
            t.ctx.machine.set(Hardware {
                cpu: "AMD Ryzen 7 9800X3D 8-Core Processor".to_owned(),
                cpu_vendor: "AuthenticAMD".to_owned(),
                threads: 16,
                cpu_layout: Some(CpuLayout {
                    cores: 8,
                    threads: 16,
                    fast: 8,
                    fast_threads: 16,
                    classes: 1,
                    middle: 0,
                }),
                ..Hardware::default()
            });
            for (threads, extra, expected) in [
                (
                    "Auto",
                    "",
                    &["BUNT_PRELOAD_THREADS=5", "BUNT_PRELOAD_THREADS_HELD=auto"][..],
                ),
                ("Few", "", &["BUNT_PRELOAD_THREADS=low"]),
                ("Max", "", &["BUNT_PRELOAD_THREADS=max"]),
                (
                    "Auto",
                    "BUNT_PRELOAD_THREADS=3",
                    &["BUNT_PRELOAD_THREADS=3"],
                ),
                (
                    "Auto",
                    "BUNT_PRELOAD_THREADS_HELD=0",
                    &["BUNT_PRELOAD_THREADS=5", "BUNT_PRELOAD_THREADS_HELD=0"],
                ),
            ] {
                t.ctx
                    .change(&[("CompileThreads", threads), ("Extra", extra)])
                    .unwrap();
                compile(&t.ctx, &Script::default()).unwrap();
                let env = fs::read_to_string(t.dir().join("bunt/bin/bunt-engine.exe.env")).unwrap();
                let told: Vec<_> = env
                    .lines()
                    .filter(|l| l.contains("PRELOAD_THREADS"))
                    .collect();
                assert_eq!(told, expected, "{threads} {extra}");
            }
            // Play itself is as it was.
            t.ctx
                .change(&[("CompileThreads", "Auto"), ("Extra", "")])
                .unwrap();
            let settings = t.ctx.settings();
            let hardware = t.ctx.machine.for_rules(&settings);
            let plan = launch::plan(&t.ctx, &hardware, &settings, Run::Play, None);
            assert_eq!(plan.env.text("BUNT_PRELOAD_THREADS"), "5");
            assert!(!plan.env.contains("BUNT_PRELOAD_THREADS_HELD"));
        }

        #[test]
        fn a_new_pc_is_offered_the_preparation_until_one_is_through() {
            for (name, script, source, offered) in [
                ("compile-new", "exit 3", "Environment.Exit(3);", true),
                ("compile-new-done", "exit 0", "Environment.Exit(0);", false),
            ] {
                let t = install(name, script, source);
                t.ctx.change(&[("Extra", "BUNT_PREPARE_NEW=1")]).unwrap();
                let is_new = || crate::shaders::is_new(&t.ctx, &t.ctx.settings());
                assert!(is_new());
                compile(&t.ctx, &Script::default()).unwrap();
                assert_eq!(is_new(), offered, "{name}");
                let env = fs::read_to_string(t.dir().join("bunt/bin/bunt-engine.exe.env")).unwrap();
                assert!(env.lines().any(|l| l == "BUNT_PREPARE_NEW=1"), "{env}");
            }
        }

        #[test]
        fn an_engine_that_knows_no_shaders_is_no_error_and_a_crash_is() {
            let t = install("compile-empty", "exit 3", "Environment.Exit(3);");
            let ui = Script::default();
            compile(&t.ctx, &ui).unwrap();
            assert_eq!(ui.told(), [text!("msg.shaderEmpty").english()]);
            let t = install(
                "compile-crash",
                "echo 'device lost' >&2; exit 101",
                r#"Console.Error.WriteLine("device lost"); Environment.Exit(101);"#,
            );
            let end = compile(&t.ctx, &Script::default());
            assert_eq!(
                end,
                Err(Stop::Failed(vec![
                    text!("shaders.stopped", &101),
                    text!("shaders.saveLogs")
                ]))
            );
        }

        #[test]
        fn a_cancelled_compile_ends_the_compiler_and_a_closing_launcher_leaves_it() {
            let t = install(
                "compile-cancel",
                "echo $$ > \"$0.id\"; exec sleep 60",
                r#"File.WriteAllText(own + ".id", "" + System.Diagnostics.Process.GetCurrentProcess().Id);
                System.Threading.Thread.Sleep(60000);"#,
            );
            let ui = Script::default();
            ui.stop.store(true, Ordering::Relaxed);
            let start = Instant::now();
            assert_eq!(compile(&t.ctx, &ui), Err(Stop::Cancelled));
            assert!(start.elapsed() < Duration::from_secs(20));
            assert_eq!(logs(&t, "txt"), Vec::<String>::new());

            t.ctx.jobs.close();
            let id = t.dir().join("bunt/bin/bunt-engine.exe.id");
            let _ = fs::remove_file(&id);
            assert_eq!(compile(&t.ctx, &ui), Err(Stop::Cancelled));
            while fs::read_to_string(&id).is_ok_and(|id| id.is_empty()) || !id.exists() {
                assert!(start.elapsed() < Duration::from_secs(20));
                thread::sleep(Duration::from_millis(20));
            }
            let id: u32 = fs::read_to_string(&id).unwrap().trim().parse().unwrap();
            assert!(!process::wait_gone(&[id], Duration::ZERO));
            process::end(&[id]);
        }

        #[test]
        fn without_a_log_folder_it_still_compiles() {
            let t = install("compile-no-log", "", "");
            t.file("bunt/logs", "a file in the way");
            let ui = Script::default();
            compile_with(&t.ctx, &ui, false, |command| {
                // Keep the console fallback invisible during tests.
                #[cfg(windows)]
                std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
                command.spawn()
            })
            .unwrap();
            assert_eq!(
                ui.told(),
                [
                    text!("shaders.noLog").english(),
                    text!("msg.shaderReady").english()
                ]
            );
        }

        /// A new driver refuses what is on disk, which the engine finds out only by using it.
        #[test]
        fn the_engine_makes_every_shader_again_only_when_asked_or_told_by_the_player() {
            let t = install("compile-every", "", "");
            let env = |every: bool| {
                compile_for(&t.ctx, &Script::default(), every).unwrap();
                let env = fs::read_to_string(t.dir().join("bunt/bin/bunt-engine.exe.env")).unwrap();
                let of = env.lines().find(|l| l.starts_with("BUNT_PRECOMPILE_ALL="));
                of.map(str::to_owned)
            };
            assert_eq!(env(false), None);
            assert_eq!(env(true).as_deref(), Some("BUNT_PRECOMPILE_ALL=1"));
            t.change(&[("Extra", "BUNT_PRECOMPILE_ALL=0")]).unwrap();
            assert_eq!(env(true).as_deref(), Some("BUNT_PRECOMPILE_ALL=0"));
        }

        #[test]
        fn a_missing_engine_says_what_to_do() {
            let t = testing::ctx("compile-missing");
            let engine = t.ctx.install.engine();
            assert_eq!(
                compile(&t.ctx, &Script::default()),
                Err(text!("shaders.noEngine", &engine.display()).into())
            );
        }
    }
}
