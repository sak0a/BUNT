//! `Get-LaunchDiagnosis`: what the end of a run's log says about why it failed. Only fixed messages and numbers from the
//! log are shown, never a line of it.

use std::sync::LazyLock;

use regex::Regex;

use super::logs::without_colours;
use super::pattern;
use crate::process::{hidden, system32};
use crate::text;
use crate::text::Text;
use crate::transfer::plain;

/// How a program ends that an Application Control policy, such as Smart App Control, refused a file of.
const BLOCKED: u32 = 0xC0E9_0002;

/// Windows let the engine not start, so its log is empty: what refused it, and which file when Windows tells.
pub fn blocked(code: Option<i32>) -> Option<Vec<Text>> {
    (code? == BLOCKED.cast_signed()).then(|| {
        let mut lines = vec![text!("msg.fileBlocked")];
        lines.extend(blocked_file().map(|name| plain(name.as_bytes())));
        lines
    })
}

/// `Get-BlockedFile`: the newest of the last ten minutes in Windows' Code Integrity log. Not every account may read it.
fn blocked_file() -> Option<String> {
    let query = "*[System[(EventID=3077) and TimeCreated[timediff(@SystemTime) <= 600000]]]";
    let found = hidden(&system32("wevtutil.exe"))
        .args(["qe", "Microsoft-Windows-CodeIntegrity/Operational"])
        .args([&format!("/q:{query}"), "/rd:true", "/c:50", "/f:xml"])
        .output()
        .ok()?;
    file_of_engine(&String::from_utf8_lossy(&found.stdout))
}

/// The second value of an event is the file, the fourth the process that asked for it. Only the file's own name counts:
/// the folder can name the player.
fn file_of_engine(events: &str) -> Option<String> {
    static VALUE: LazyLock<Regex> = pattern!(r"<Data(?: [^>]*)?>([^<]*)</Data>");
    static NAME: LazyLock<Regex> = pattern!(r"^[\w .()+-]{1,100}$");
    let last = |path: &str| path.rsplit('\\').next().unwrap_or_default().to_owned();
    events.split("</Event>").find_map(|event| {
        let values: Vec<_> = VALUE
            .captures_iter(event)
            .map(|c| c[1].to_owned())
            .collect();
        let engine = values.get(3).map(|process| last(process))?;
        let ours = crate::process::ENGINES
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&engine));
        let file = last(&values[1]);
        (ours && NAME.is_match(&file)).then_some(file)
    })
}

pub fn diagnosis(tail: &str, commit: &str) -> Vec<Text> {
    static UNSUPPORTED: LazyLock<Regex> = pattern!(concat!(
        r"(?im)no table of the pieces' functions for this build \(pieces\): streamed buffers cannot be bound",
        r"(?: \(build ([a-f0-9]{16})\))?",
    ));
    static BARRIERS: LazyLock<Regex> =
        pattern!(r"(?im)^Error: Jaxe requires D3D12 enhanced barriers \(0x887A0004\)\.\s*$");
    static SOFTWARE: LazyLock<Regex> =
        pattern!("(?i)no compatible hardware adapter selected; D3D12 returned a software adapter");
    // `jaxe-gpu` `host/card_choice.rs`. The card's name has no more than these characters.
    static SILENT: LazyLock<Regex> = pattern!(
        r"(?im)^Error: Your graphics card \(([a-z0-9 .()+_@/-]{1,80})\) does not answer\."
    );
    static SHADERS: LazyLock<Regex> = pattern!(
        r"(?im)^Error: (?:no replacement shaders:|the replacement shaders' folder [^\r\n]* cannot be read:)"
    );
    // The engine's own cache folders with their own cause. The folder of the game's data has other names.
    static DENIED: LazyLock<Regex> = pattern!(concat!(
        r"(?im)^Error: creating [^\r\n]*[\\/](images|shaders|dstorage|pipelines)",
        r"(?:[ \t]*\r?\n(?:[ \t]*\r?\n)?Caused by:\r?\n[ \t]+|: )",
        r"[^\r\n]*\(os error 5\)[ \t]*\r?$",
    ));
    static NOT_PE64: LazyLock<Regex> =
        pattern!(r"(?im)^Error: unsupported image: expected PE32\+, found Pe32[ \t]*\r?$");
    // Match the loader's own cause, never an unrelated warning later in the log.
    static DISK_FULL: LazyLock<Regex> = pattern!(concat!(
        r"(?im)^Error: writing (?:[^\r\n]*[\\/])?jaxe-image-[0-9a-f]{16}\.tmp",
        r"(?:[ \t]*\r?\n(?:[ \t]*\r?\n)?Caused by:\r?\n[ \t]+|: )",
        r"[^\r\n]*\(os error 112\)[ \t]*\r?$",
    ));
    static NO_PAGE: LazyLock<Regex> = pattern!(concat!(
        r"(?im)^Error: no page near the image[ \t]*\r?\n(?:[ \t]*\r?\n)?Caused by:\r?\n[ \t]+",
        r"[^\r\n]*\(os error 1455\)[ \t]*\r?$",
    ));
    static STALLED: LazyLock<Regex> =
        pattern!(r"(?im)^Error: precompile stalled during [^\r\n]* after 60s without progress\b");
    // Idea: Jaxe #1125 (GPL-3.0-or-later).
    static INCOMPLETE: LazyLock<Regex> = pattern!(concat!(
        r"(?im)^Error: precompile incomplete after ([1-9][0-9]{0,18})",
        r" driver or memory failures[ \t]*\r?$",
    ));
    static RUNTIME: LazyLock<Regex> =
        pattern!(r"(?im)^Error: Jaxe could not initialize Direct3D 12 \(0x887E0003\)\.\s*$");
    static MISMATCH: LazyLock<Regex> = pattern!(r"(?i)\b0x887E0003\b");
    static NO_DEVICE: LazyLock<Regex> = pattern!(r"(?im)^Error: no D3D12 device\s*$");
    static MEMORY: LazyLock<Regex> = pattern!("(?i)memory allocation of ");

    if let Some(found) = UNSUPPORTED.captures(tail) {
        return vec![match found.get(1) {
            Some(build) => text!(
                "reports.unsupportedBuild",
                text!("msg.unsupportedBuild"),
                build.as_str()
            ),
            None => text!("msg.unsupportedBuild"),
        }];
    }
    if NOT_PE64.is_match(tail) {
        return vec![text!("reports.notPe64")];
    }
    if DISK_FULL.is_match(tail) {
        return vec![text!("reports.diskFull")];
    }
    let simple = if NO_PAGE.is_match(tail) {
        text!("msg.commitLimit")
    } else if BARRIERS.is_match(tail) {
        text!("msg.enhancedBarriers")
    } else if SOFTWARE.is_match(tail) {
        text!("msg.softwareAdapter")
    } else if let Some(found) = SILENT.captures(tail) {
        text!("reports.cardSilent", &found[1])
    } else if SHADERS.is_match(tail) {
        text!("msg.shaderFolder")
    } else if let Some(found) = DENIED.captures(tail) {
        text!(
            "msg.cacheDenied",
            &found[1],
            text!("tool.Shader Cache Folder")
        )
    } else if STALLED.is_match(tail) {
        text!(
            "msg.shaderStall",
            text!("tool.Compile Shaders"),
            text!("tool.Save Logs")
        )
    } else if let Some(found) = INCOMPLETE.captures(tail) {
        text!(
            "msg.shaderFailures",
            &found[1],
            text!("tool.Compile Shaders"),
            text!("tool.Save Logs")
        )
    } else if RUNTIME.is_match(tail) || (MISMATCH.is_match(tail) && NO_DEVICE.is_match(tail)) {
        text!("msg.d3dRuntime")
    } else if MEMORY.is_match(tail) {
        return commit_limit(tail, commit).unwrap_or_default();
    } else {
        return vec![];
    };
    vec![simple]
}

/// Memory that Windows did not give: only when the same run was refused memory for streamed data before.
fn commit_limit(tail: &str, commit: &str) -> Option<Vec<Text>> {
    static FAILED: LazyLock<Regex> =
        pattern!(r"(?im)^[ \t]*memory allocation of ([0-9]{1,20}) bytes failed[ \t]*\r?$");
    static REFUSED: LazyLock<Regex> = pattern!("(?i)the host refused to commit pages of the arena");
    static LIMIT: LazyLock<Regex> = pattern!(r"(?i)\b(?:os error |win32_error=)1455\b");
    static LENGTH: LazyLock<Regex> = pattern!(r"(?i)\blen=0x([a-f0-9]{1,15})\b");
    static USED: LazyLock<Regex> = pattern!(r"(?i)\bsystem_committed_bytes=([0-9]{1,18})\b");
    static MOST: LazyLock<Regex> = pattern!(r"(?i)\bsystem_commit_limit_bytes=([0-9]{1,18})\b");
    let failed = FAILED.captures(tail)?;
    let before = commit.to_owned() + &tail[..failed.get(0)?.start()];
    // The error and the sizes must be on the line of the refusal itself.
    let refusal = REFUSED.find_iter(&before).find_map(|found| {
        let breaks = ['\r', '\n'];
        let start = before[..found.start()].rfind(breaks).map_or(0, |at| at + 1);
        let end = before[found.start()..]
            .find(breaks)
            .map_or(before.len(), |at| found.start() + at);
        let line = without_colours(&before[start..end]);
        LIMIT.is_match(&line).then_some(line)
    })?;
    let mut lines = vec![text!("msg.commitLimit")];
    if let Some(length) = LENGTH.captures(&refusal) {
        let size = i64::from_str_radix(&length[1], 16).ok()?;
        lines.push(text!("msg.commitRequest", &size, &failed[1]));
    }
    let bytes = |pattern: &Regex| pattern.captures(&refusal)?[1].parse::<u64>().ok();
    if let (Some(used), Some(most)) = (bytes(&USED).filter(|used| *used > 0), bytes(&MOST)) {
        // `{0:F1}` rounds a half up.
        let megabytes = |bytes: u64| {
            let tenths = (bytes * 10 + (1 << 19)) >> 20;
            format!("{}.{}", tenths / 10, tenths % 10)
        };
        lines.push(text!(
            "msg.commitSample",
            &megabytes(used),
            &megabytes(most)
        ));
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(file: &str, process: &str) -> String {
        let folder = r"\Device\HarddiskVolume3\Private User";
        format!(
            "<Event xmlns='x'><System><EventID>3077</EventID></System><EventData>\
             <Data Name='FileNameLength'>9</Data><Data Name='File Name'>{folder}\\{file}</Data>\
             <Data Name='ProcessNameLength'>9</Data><Data Name='Process Name'>{folder}\\{process}</Data>\
             <Data Name='Requested Signing Level'>2</Data></EventData></Event>\r\n"
        )
    }

    #[test]
    fn a_start_that_windows_blocked_is_told_with_the_file_alone() {
        assert_eq!(blocked(None), None);
        assert_eq!(blocked(Some(-1_073_741_819)), None);
        let lines = blocked(Some(-1_058_471_934)).expect("the code of a blocked file");
        assert!(lines[0].english().starts_with("Windows blocked a file"));

        // The newest comes first, and other programs have theirs in the same log.
        let log = [
            event("other.dll", "other.exe"),
            event("dxgi.dll", "JAXE.exe"),
            event("older.dll", "jaxe.exe"),
        ]
        .concat();
        assert_eq!(file_of_engine(&log).as_deref(), Some("dxgi.dll"));
        for nothing in [
            "",
            "Access is denied.",
            &event("a.dll", "other.exe"),
            &event("a&lt;b.dll", "jaxe.exe"),
        ] {
            assert_eq!(file_of_engine(nothing), None, "{nothing}");
        }
    }
}
