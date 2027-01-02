//! Whether a run crashed: `Invoke-CrashCheck` up to its question, from the run's log, the crash records and the exit
//! code.

use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use regex::Regex;

use super::bundle::{Entry, is_run, is_title_crash, newest, run_stamp};
use super::headline::{Session, latest};
use super::logs::run_end;
use super::{diagnosis, pattern, title_folder};
use crate::ctx::Ctx;
use crate::text;
use crate::text::Text;
use crate::transfer::plain;

/// A run whose end is still to be looked at.
#[derive(Clone, Debug, Default)]
pub struct Check {
    pub id: u64,
    pub session: Session,
    pub code: Option<i32>,
    pub attempts: u32,
    /// The look at the newest run when the launcher starts, which it may have missed.
    pub startup: bool,
}

pub enum Look {
    Nothing(String),
    /// The logs may still be written.
    Wait(String),
    Crash(Box<Crash>),
}

/// What is known when the player is asked.
#[derive(Debug)]
pub struct Crash {
    pub session: Session,
    /// `detected: ...`, for the note.
    pub reason: String,
    pub diagnosis: Vec<Text>,
    /// Of an end that was none by itself: `0xC0000005`.
    pub code: Option<String>,
    /// `$exitDetail`: the exit code and where the run stopped, for the question alone.
    pub detail: Vec<Text>,
    /// Only the exit code tells of it, so no log may give it a name; and whether there is a log of it.
    pub exit: Option<bool>,
    pub gpu: bool,
    pub device_removed: bool,
    /// The program an RTX 50 was lost with, by the engine's word, which can be left out.
    pub leave_out: Option<String>,
    /// The time of the newest evidence, for `CrashSeen`.
    pub ticks: i64,
    pub startup: bool,
}

/// `DateTime.Ticks` in UTC, which `CrashSeen` holds.
pub fn ticks(time: SystemTime) -> i64 {
    const UNIX: i64 = 621_355_968_000_000_000;
    let nanos = |d: Duration| i64::try_from(d.as_nanos() / 100).unwrap_or(i64::MAX - UNIX);
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(since) => UNIX + nanos(since),
        Err(before) => UNIX - nanos(before.duration()),
    }
}

fn back(time: SystemTime, seconds: u64) -> SystemTime {
    time.checked_sub(Duration::from_secs(seconds))
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// The newest evidence of a crash and the run it belongs to.
struct Evidence {
    last: Option<Entry>,
    run: Option<Entry>,
    /// The newest record of `crashes.log`, when that was looked into.
    record: Option<String>,
}

fn evidence(ctx: &Ctx, check: &Check, seen: i64) -> Evidence {
    static WAITED: LazyLock<Regex> =
        pattern!("(?i)^jaxe: host GPU (?:not responding|responding again):");
    static RECORDS: LazyLock<Regex> = pattern!(r"(?im)^unix time \d+, process \d+\r?$");
    let session = &check.session;
    let earlier = |entry: &Entry| session.before.is_none_or(|before| entry.changed < before);
    let run = match &session.path {
        Some(path) => Entry::at(path),
        None => newest(&ctx.install.logs(), is_run)
            .into_iter()
            .find(earlier),
    };
    let (mut last, mut title_crash) = (None, None);
    if let Some(title) = title_folder(ctx, &ctx.settings()) {
        title_crash = newest(&title.join("temp"), is_title_crash)
            .into_iter()
            .find(earlier);
        last = Entry::at(&title.join("crashes.log"))
            .filter(earlier)
            .filter(|last| {
                title_crash
                    .as_ref()
                    .is_none_or(|crash| crash.changed <= last.changed)
            });
    }
    let mut record = None;
    if let Some(crashes) = last.as_ref().filter(|last| ticks(last.changed) > seen) {
        // The engine also writes about waits that ended well. Those alone are no crash.
        let text = run_end(&crashes.path).tail;
        record = match text {
            Some(text) if RECORDS.is_match(&text) => {
                latest(&text, session, run.as_ref().map(|run| run.made))
            }
            text => text,
        };
        if record.as_ref().is_none_or(|record| WAITED.is_match(record)) {
            last = None;
        }
    }
    Evidence {
        last: last.or(title_crash),
        run,
        record,
    }
}

/// `$exitDetail`: the exit code, the place of the last unhandled exception when it is the one the game ended with, and
/// for the usual ones the name of the log. Never the place of an exception the game went on from. `run`: the log, when it
/// is surely the one of this end.
fn exit_detail(tail: &str, code: Option<&str>, run: Option<&str>) -> Vec<Text> {
    static EXCEPTION: LazyLock<Regex> = pattern!(r"(?im)^jaxe: unhandled exception\b[^\r\n]*");
    static PLACE: LazyLock<Regex> = pattern!(concat!(
        r"(?i)^jaxe: unhandled exception (0x80000003|0xc0000005|0xc00000fd) at ",
        r"([a-z0-9_.-]{1,100}\.(?:dll|exe)\+0x[0-9a-f]{1,16}|0x[0-9a-f]{1,16})(?:\s|$)",
    ));
    let run = run.filter(|run| run_stamp(run).is_some());
    let place = run
        .and_then(|_| EXCEPTION.find_iter(tail).last())
        .and_then(|last| PLACE.captures(last.as_str()))
        .filter(|place| code.is_none_or(|code| place[1].eq_ignore_ascii_case(code)));
    let mut lines = vec![];
    match (code, &place) {
        (Some(code), Some(place)) => {
            lines.push(text!("reports.exitCode", &format!("{code}  {}", &place[2])));
        }
        (Some(code), None) => lines.push(text!("reports.exitCode", code)),
        (None, Some(place)) => {
            lines.push(plain(format!("{}  {}", &place[1], &place[2]).as_bytes()))
        }
        (None, None) => {}
    }
    let usual = ["0x80000003", "0xC0000005", "0xC00000FD"];
    if let Some(run) = run
        && code.map_or(place.is_some(), |code| usual.contains(&code))
    {
        lines.push(plain(run.as_bytes()));
    }
    lines
}

/// `Invoke-CrashCheck` up to the question.
pub fn look(ctx: &Ctx, check: &Check) -> Look {
    static FATAL: LazyLock<Regex> = pattern!(concat!(
        r"(?im)^(?:jaxe: (?:host GPU failure:|unhandled exception\b|panic on thread\b)",
        r"|host abort \(the process exits with code 3\)|thread .+ panicked at )",
        r"|(?:copies back: |mips: the title's branch )[^\r\n]*; stopping\s*$",
        r"|title: (?:aborts|calls terminate|passed an invalid parameter)\b",
        r"|host GPU device removed (?:after|while)\b",
    ));
    static GPU: LazyLock<Regex> =
        pattern!(r"(?im)^jaxe: host GPU failure:|host GPU device removed (?:after|while)\b");
    static GPU_RECORD: LazyLock<Regex> = pattern!("(?i)^jaxe: host GPU failure:");
    static CLEAN: LazyLock<Regex> = pattern!(r"(?i)title: suspending \((?:window closed|quit)");
    static REMOVED: LazyLock<Regex> = pattern!("(?i)device removed");
    // `jaxe-gpu` `rtx50.rs` ends the failure with it, on an RTX 50 alone.
    static LOST_WITH: LazyLock<Regex> =
        pattern!("; rtx 50: mesh program ([0-9a-f]{16}) was among the work on the card");
    static BENCH: LazyLock<Regex> = pattern!(r"(?i)drive bench: the done file is written \(");

    let session = &check.session;
    let seen: i64 = ctx.settings().get("CrashSeen").trim().parse().unwrap_or(0);
    let Evidence {
        mut last,
        mut run,
        record,
    } = evidence(ctx, check, seen);
    let code = check
        .code
        .map_or_else(|| "unknown".to_owned(), |code| format!("0x{code:08X}"));
    let abnormal = check.code.is_some_and(|code| code != 0);
    // What is older than a run we saw starting is not its own. Some drives keep times only to two seconds.
    if let Some(started) = session.started {
        let since = back(started, 2);
        last = last.filter(|last| last.changed >= since);
        run = run.filter(|run| session.path.is_some() || run.changed >= since);
    } else if let Some(run) = &run {
        last = last.filter(|last| last.changed >= back(run.made, 2));
    }
    last = last.filter(|last| ticks(last.changed) > seen);
    let handled = run.as_ref().is_some_and(|run| ticks(run.changed) <= seen);
    if !abnormal && last.is_none() && handled {
        return Look::Nothing(format!("skip: already handled, exit {code}"));
    }
    let end = run.as_ref().map(|run| run_end(&run.path));
    let unreadable = end.as_ref().is_some_and(|end| end.tail.is_none());
    let (tail, start) = end.map(|end| (end.tail, end.start)).unwrap_or_default();
    let tail = tail.unwrap_or_default();
    // Only messages about the end count. First-chance exceptions, stalls and the driver's ordinary diagnostics do not.
    let diagnosis = diagnosis(&tail, &start, check.code);
    let fatal = FATAL.is_match(&tail) || !diagnosis.is_empty();
    let fresh = last.as_ref().is_some_and(|last| {
        is_title_crash(&last.name)
            && session
                .started
                .is_some_and(|started| last.changed >= started)
    });
    let quiet = match (&last, &run) {
        (Some(last), Some(run)) => last.changed <= run.changed,
        (last, _) => last.is_none(),
    };
    // Closing the game from outside gives one of these codes.
    let closed = !abnormal || matches!(check.code, Some(-1 | 1 | -1_073_741_510));
    // `bench-watch.ps1` ends the game once the drive has written that it is done or gives up. That is no crash.
    if !check.startup && check.code == Some(-1) && !fatal && last.is_none() && BENCH.is_match(&tail)
    {
        return Look::Nothing(format!(
            "skip: benchmark closed by bench-watch, exit {code}"
        ));
    }
    if !fatal && !fresh && CLEAN.is_match(&tail) && quiet && closed {
        return Look::Nothing(format!("skip: normal quit, exit {code}"));
    }
    let too_early = !check.startup && !fatal && last.is_none() && (tail.is_empty() || !abnormal);
    if check.attempts < 3 && (unreadable || too_early) {
        let attempt = check.attempts;
        return Look::Wait(format!("retry {attempt}: waiting for logs, exit {code}"));
    }
    if !fatal && last.is_none() && !abnormal {
        let reason = if unreadable {
            "unreadable log"
        } else {
            "no crash evidence"
        };
        return Look::Nothing(format!("skip: {reason}, exit {code}"));
    }
    let of_run = run.as_ref().filter(|_| fatal || abnormal);
    let newest = last
        .iter()
        .chain(of_run)
        .map(|entry| ticks(entry.changed))
        .max()
        .unwrap_or(0);
    if !abnormal && newest <= seen {
        return Look::Nothing("skip: already handled".to_owned());
    }
    if check.startup && seen == 0 && newest < ticks(back(SystemTime::now(), 24 * 60 * 60)) {
        return Look::Nothing("skip: old crash on first start".to_owned());
    }
    let from_record = !fatal && last.as_ref().is_some_and(|last| last.name == "crashes.log");
    let reason = if fatal {
        "fatal log"
    } else if last.is_some() {
        "crash record"
    } else {
        "abnormal exit"
    };
    let of_this = session.path.is_some() || session.started.is_some() || (check.startup && fatal);
    let run_name = run.as_ref().filter(|_| of_this).map(|run| &*run.name);
    let detail = exit_detail(&tail, abnormal.then_some(&*code), run_name);
    // The engine never ran, so its log says nothing of this end either.
    let blocked = diagnosis
        .first()
        .is_some_and(|line| line.key == "msg.fileBlocked");
    Look::Crash(Box::new(Crash {
        detail,
        reason: format!(
            "detected: {reason}, exit {code}, attempt {}",
            check.attempts
        ),
        exit: (abnormal && (!fatal || blocked) && last.is_none())
            .then_some(run.is_some() && !unreadable),
        // Ordinary diagnostics about the device are also in logs of other crashes and of normal ends.
        gpu: GPU.is_match(&tail)
            || matches!(
                check.code.map(|code| code as u32),
                Some(0x887A_0005..=0x887A_0007)
            )
            || (from_record && record.is_some_and(|record| GPU_RECORD.is_match(&record))),
        device_removed: REMOVED.is_match(&tail),
        leave_out: LOST_WITH.captures(&tail).map(|lost| lost[1].to_owned()),
        session: Session {
            path: run.map(|run| run.path),
            ..session.clone()
        },
        code: abnormal.then_some(code),
        ticks: newest,
        startup: check.startup,
        diagnosis,
    }))
}
