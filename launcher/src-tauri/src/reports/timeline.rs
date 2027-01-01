//! `Add-ReportEvents`: an index of a run's log for those who read the report. Only what is in the log of the same zip,
//! and only fixed words and numbers: no names of threads, stacks or the rest of a crash line.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::logs::{units, without_colours};
use super::pattern;

/// The latest of each kind that stay, so that a burst of spikes takes no mark or stall away.
const PER_KIND: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Boot,
    Mark,
    Spike,
    Stall,
    Failure,
    Attribution,
}

#[derive(Default)]
pub struct Timeline {
    total: usize,
    /// In the order of the log.
    rows: Vec<(Kind, String)>,
    /// The whole run's, even when only the end of its log is there.
    totals: Option<String>,
    worst: Option<(f64, String)>,
}

impl Timeline {
    /// Adds the events of whole lines.
    pub fn add(&mut self, text: &str) {
        const SIGNS: [&str; 7] = [
            "perf log: mark",
            "frame spike ",
            "stall: no ",
            "jaxe: ",
            "hitch totals",
            "boot stage=",
            "hitch attribution",
        ];
        // A spike's line can carry other text in between. `$` is before the line's end, so `\r` may be in the match.
        static EVENT: LazyLock<Regex> = pattern!(concat!(
            r"(?m)^(?:(?<at>[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]{1,9})?Z) +(?:",
            r"INFO jaxe_gpu::perflog: perf log: mark mark=(?<mark>[0-9]{1,10})",
            r"(?<fields>(?: (?:frame|pipelines_pending|dropped_since_reset|shader_misses|errors|warnings)=[0-9]{1,20}){0,6}",
            r"(?: category=(?:general|visual|audio|stutter|input|streaming))?)\r?$",
            r"|INFO jaxe_gpu::session: boot stage=(?<boot>start|prepared|mapped|device|title|first_present|first_scene) elapsed_ms=(?<ms>[0-9]{1,20})\r?$",
            r"|INFO jaxe_gpu::host: hitch totals ge100_ms=(?<hitches>[0-9]{1,10}) ge500_ms=(?<freezes>[0-9]{1,10})\r?$",
            r"|INFO jaxe_gpu::frame_trace: hitch attribution frame=(?<hitch>[0-9]{1,20}) interval_us=(?<interval>[0-9]{1,10}) ",
            r"signal=(?<signal>cpu_prepare|gpu_wait|compilation|streaming|present|unexplained) strongest_us=(?<strongest>[0-9]{1,20})",
            // Newer engines add numbers and the name of a phase of their own. Nothing else may follow.
            r"(?: (?:accounted_us|unexplained_us|submission_lock_us|blocked_us|texture_submit_us|sync_us|queue_wait_us|frame_wait_us",
            r"|residency_us|upload_pending_bytes|gpu_busy_est_us)=[0-9]{1,20}| phase_us=(?<busy>[0-9]{1,20})",
            r#"| phase="(?:none|(?<phase>lock|plan|blocked|sweep|begin|ask_once|steps|preludes|flush|snapshots|pieces_send|texture_send|small_send"#,
            r#"|card_before|execute|after|sync|queue|join|most|land|release|present|signal|wait|frame_wait))"){0,13}\r?$"#,
            r"|INFO jaxe_gpu::overlay::threads: frame spike (?<spike>[0-9]{1,10}\.[0-9]) ms \(recent median (?<median>[0-9]{1,10}\.[0-9]) ms\), ",
            r"GPU waits (?<gpu>[0-9]{1,20}\.[0-9]) ms, longest pipeline wait (?<pipeline>[0-9]{1,20}\.[0-9]) ms\. ",
            r"Nearby sample(?<sample>[^\r\n]*) frame=(?<slow>[0-9]{1,20})\r?$",
            r"|WARN jaxe_gpu::stall: stall: no (?<progress>frame begun|successful Present) for (?<stall>[0-9]{1,20}) s \(frame (?<still>[0-9]{1,20})\);)",
            r"|jaxe: (?<failure>host GPU failure|host GPU not responding|unhandled exception|panic on thread|host abort)\b)",
        ));
        if !SIGNS.iter().any(|sign| text.contains(sign)) {
            return;
        }
        for event in EVENT.captures_iter(&without_colours(text)) {
            self.event(&event);
        }
    }

    fn event(&mut self, found: &Captures) {
        let get = |name| found.name(name).map_or("", |m| m.as_str());
        let has = |name| found.name(name).is_some();
        let at = get("at");
        let (kind, line) = if has("hitches") {
            self.totals = Some(format!(
                "Run totals at {at}  >=100 ms {}  >=500 ms {}",
                get("hitches"),
                get("freezes")
            ));
            return;
        } else if has("signal") {
            let mut line = format!(
                "{at}  hitch frame={}  {} us  signal={}  strongest={} us",
                get("hitch"),
                get("interval"),
                get("signal"),
                get("strongest")
            );
            if has("phase") && has("busy") {
                line += &format!("  phase={} {} us", get("phase"), get("busy"));
            }
            (Kind::Attribution, line)
        } else if has("boot") {
            (
                Kind::Boot,
                format!("{at}  boot {}  +{} ms", get("boot"), get("ms")),
            )
        } else if has("mark") {
            (
                Kind::Mark,
                format!("{at}  mark #{}{}", get("mark"), get("fields")),
            )
        } else if has("spike") {
            if units(get("sample")) > 2048 {
                return;
            }
            let line = format!(
                "{at}  spike frame={}  {} ms, median {} ms, GPU waits {} ms, longest pipeline wait {} ms",
                get("slow"),
                get("spike"),
                get("median"),
                get("gpu"),
                get("pipeline")
            );
            let length = get("spike").parse().unwrap_or(0.0);
            if self
                .worst
                .as_ref()
                .is_none_or(|(longest, _)| length > *longest)
            {
                self.worst = Some((length, line.clone()));
            }
            (Kind::Spike, line)
        } else if has("stall") {
            let line = format!(
                "{at}  stall frame={}  no {} for {} s",
                get("still"),
                get("progress"),
                get("stall")
            );
            (Kind::Stall, line)
        } else {
            (
                Kind::Failure,
                format!("time unavailable  {}", get("failure")),
            )
        };
        self.total += 1;
        if self.rows.iter().filter(|(k, _)| *k == kind).count() >= PER_KIND
            && let Some(oldest) = self.rows.iter().position(|(k, _)| *k == kind)
        {
            self.rows.remove(oldest);
        }
        self.rows.push((kind, line));
    }

    /// The text of `timeline-<stamp>.txt`, `None` without events. `excerpt`: the zip has only the end of the log.
    pub fn text(&self, log: &str, excerpt: bool) -> Option<String> {
        if self.total == 0 && self.totals.is_none() {
            return None;
        }
        let scope = if excerpt { "log excerpt" } else { "full log" };
        let mut lines = vec![
            format!(
                "{log} ({scope})  {} of {} events, latest {PER_KIND} per type",
                self.rows.len(),
                self.total
            ),
            "Log order, UTC. Spike reports can arrive late. Compare frame numbers. Waits can overlap."
                .to_owned(),
        ];
        lines.extend(self.totals.clone());
        if let Some((_, worst)) = &self.worst
            && !self.rows.iter().any(|(_, line)| line == worst)
        {
            lines.push(format!("Largest earlier logged spike  {worst}"));
        }
        lines.extend(self.rows.iter().map(|(_, line)| line.clone()));
        Some(lines.join("\r\n") + "\r\n")
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    /// As the engine's own `log` writes them: with a phase, with the two figures it does not always have, and without a
    /// phase.
    const LINES: [&str; 3] = [
        "2026-12-30T09:37:58.053565Z  INFO jaxe_gpu::frame_trace: hitch attribution frame=705 interval_us=96539 signal=cpu_prepare strongest_us=70000 accounted_us=71000 unexplained_us=25539 phase=\"blocked\" phase_us=61234 submission_lock_us=12 blocked_us=61234 texture_submit_us=0 sync_us=0 queue_wait_us=0 frame_wait_us=0 residency_us=0",
        "2026-12-30T09:37:58.053623Z  INFO jaxe_gpu::frame_trace: hitch attribution frame=706 interval_us=96539 signal=cpu_prepare strongest_us=70000 accounted_us=71000 unexplained_us=25539 phase=\"texture_send\" phase_us=61234 submission_lock_us=12 blocked_us=61234 texture_submit_us=0 sync_us=0 queue_wait_us=0 frame_wait_us=0 residency_us=88 upload_pending_bytes=33554432 gpu_busy_est_us=15200",
        "2026-12-30T09:37:58.053640Z  INFO jaxe_gpu::frame_trace: hitch attribution frame=707 interval_us=96539 signal=unexplained strongest_us=88 accounted_us=71000 unexplained_us=25539 phase=\"none\" phase_us=0 submission_lock_us=0 blocked_us=0 texture_submit_us=0 sync_us=0 queue_wait_us=0 frame_wait_us=0 residency_us=88 upload_pending_bytes=33554432",
    ];
    const OLD: &str = "2026-12-17T20:55:03Z  INFO jaxe_gpu::frame_trace: hitch attribution frame=90 interval_us=120000 signal=gpu_wait strongest_us=90000";

    fn rows(log: &str) -> Vec<String> {
        let mut timeline = Timeline::default();
        timeline.add(log);
        timeline.rows.into_iter().map(|(_, line)| line).collect()
    }

    #[test]
    fn a_hitch_is_listed_in_the_old_form_and_with_the_figures_of_the_new_engine() {
        for end in ["\n", "\r\n"] {
            let log = [&LINES[..], &[OLD]].concat().join(end) + end;
            assert_eq!(
                rows(&log),
                [
                    "2026-12-30T09:37:58.053565Z  hitch frame=705  96539 us  signal=cpu_prepare  strongest=70000 us  phase=blocked 61234 us",
                    "2026-12-30T09:37:58.053623Z  hitch frame=706  96539 us  signal=cpu_prepare  strongest=70000 us  phase=texture_send 61234 us",
                    "2026-12-30T09:37:58.053640Z  hitch frame=707  96539 us  signal=unexplained  strongest=88 us",
                    "2026-12-17T20:55:03Z  hitch frame=90  120000 us  signal=gpu_wait  strongest=90000 us",
                ]
            );
        }
    }

    #[test]
    fn a_hitch_with_anything_else_in_its_line_is_not_listed() {
        let line = LINES[1];
        assert_eq!(rows(line).len(), 1);
        for changed in [
            line.replace("\"texture_send\"", "\"Mara\""),
            line.replace("\"texture_send\"", "texture_send"),
            line.replace("\"texture_send\"", "\"texture_send Mara\""),
            line.replace(" sync_us=0", " sync_us=C:\\Users\\Mara"),
            line.replace(" sync_us=0", " thread=Mara"),
            line.replace(" sync_us=0", " sync_us=0 Mara"),
            line.replace(" sync_us=0", " sync_us=-1"),
            line.replace(
                "residency_us=88",
                &format!("residency_us={}", "8".repeat(21)),
            ),
            line.replace("signal=cpu_prepare", "signal=Mara"),
            format!("{line} Mara"),
            format!("{line}{}", " sync_us=0".repeat(9)),
        ] {
            assert_ne!(changed, line);
            assert_eq!(rows(&changed), [""; 0], "{changed}");
        }
    }

    /// A field or a phase the engine gets later must come into the pattern, or its lines go missing again.
    #[test]
    fn the_pattern_knows_every_field_and_phase_of_the_engine() {
        let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/jaxe-gpu/src");
        // (A checkout on Windows has the source with its own line ends.)
        let trace = fs::read_to_string(engine.join("frame_trace.rs"))
            .unwrap()
            .replace("\r\n", "\n");
        let (_, fields) = trace.split_once("                strongest_us,\n").unwrap();
        let (fields, _) = fields.split_once("\"hitch attribution\"").unwrap();
        let fields: Vec<_> = fields
            .lines()
            .filter_map(|line| line.trim().split([' ', ',']).next())
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(fields.len(), 13, "{fields:?}");
        let more: String = fields
            .iter()
            .map(|name| match *name {
                "phase" => " phase=\"none\"".to_owned(),
                name => format!(" {name}=1"),
            })
            .collect();
        assert_eq!(rows(&format!("{OLD}{more}")).len(), 1, "{more}");

        let zones = fs::read_to_string(engine.join("submitzones.rs")).unwrap();
        let (_, names) = zones.split_once("const NAMES: [&str; 26] = [").unwrap();
        let (names, _) = names.split_once("];").unwrap();
        let names: Vec<_> = names.split('"').skip(1).step_by(2).collect();
        assert_eq!(names.len(), 26);
        for name in names {
            let log = LINES[0].replace("\"blocked\"", &format!("\"{name}\""));
            assert!(
                rows(&log)[0].ends_with(&format!("  phase={name} 61234 us")),
                "{name}"
            );
        }
    }
}
