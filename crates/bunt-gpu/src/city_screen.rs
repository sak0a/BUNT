//! Which final pixel program each timed graphics command ran. Built only with the `city-screen`
//! feature, for an unscored diagnostic drive: it needs `BUNT_GPU_TIMING` and `BUNT_D3D12_DRED`,
//! which change how lists are submitted. It draws, binds and replaces nothing.
//!
//! The marker noted before a title command (`HostList::note_op`) carries the program in one word
//! and, for an ExecuteIndirect, the call's arguments in another. Every way of recording a draw
//! (immediate, noted lists, packed indexed calls, the native front end) ends at those markers. One
//! marker is one command, or one indirect submission whatever its limit: how many records the
//! card ran is never known here.
//!
//! `BUNT_CITY69` names a new folder outside any checkout. `draws.csv` is read by
//! `reports/city-pixel/city.py` of BUNT #74, `<sha256>.dxil` holds each program once and
//! `stages.csv` names the guest programs of each row for the mesh and pixel admission lists.
use crate::pipeline::host::HostPipeline;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// The program a host pipeline was made with, after replacements and the quad mask.
pub(crate) struct Seen {
    /// SHA-256 of the pixel shader's bytes, or `-`.
    ps: String,
    quad: bool,
    /// Why the program cannot be a candidate. `snapshot`: it may be one, but the root constants
    /// and the view it reads are not examined here, so the reader never counts it as a match.
    verdict: &'static str,
    /// The title's programs, by the hash crash reports and `BUNT_SHADER_SAVE` name them with.
    guest: String,
}

fn select(p: &HostPipeline) -> Seen {
    use bunt_shader::{Container, FourCC, HwStage, emit, native_programs};
    let guest = |i: usize| p.stages.get(i).map_or("-", |s| s.shader.hash.as_str());
    let mut seen = Seen {
        ps: "-".into(),
        quad: false,
        verdict: "no_ps",
        guest: format!("{}/{}", guest(0), guest(1)),
    };
    let Some(ps) = p.stages.get(1) else {
        return seen;
    };
    seen.quad = ps.quad || p.quad_stage;
    let key = (p.stages.len() == 2 && ps.shader.stage == "pixel")
        .then(|| save(&ps.translated().host.dxil))
        .flatten();
    let Some(key) = key else {
        seen.verdict = "pipeline";
        return seen;
    };
    seen.ps = key;
    let wave64 = || {
        let c = Container::parse(&ps.shader.container).ok()?;
        let programs = native_programs(c.part(FourCC::DXIL)?.data).ok()?;
        Some(matches!(&programs[..], [p] if p.stage == HwStage::Ps && p.wave64))
    };
    seen.verdict = if p.mesh && crate::indirect::mesh_probes_enabled() {
        "probe"
    } else if p.quad_stage || p.stages.iter().any(|s| s.translated().replaced) {
        "replaced"
    } else if !(emit::host_is_amd_vendor() && emit::host_is_amd()) {
        "profile"
    } else if wave64() != Some(true) {
        "guest"
    } else {
        "snapshot"
    };
    seen
}

/// The word for the graphics command about to be recorded with `p`, the pipeline bound to the
/// list (`None`: another one, such as the wireframe view).
pub(crate) fn mark(p: Option<&HostPipeline>) -> String {
    if session().is_none() {
        return String::new();
    }
    let frame = crate::frame::current();
    match p {
        Some(p) => p.city.get_or_init(|| select(p)).mark(frame),
        None => format!(" city69={frame},-,0,pipeline,-/-"),
    }
}

impl Seen {
    fn mark(&self, frame: u64) -> String {
        let Self {
            ps,
            quad,
            verdict,
            guest,
        } = self;
        format!(" city69={frame},{ps},{},{verdict},{guest}", u8::from(*quad))
    }
}

/// The word for an ExecuteIndirect of a signature with one argument and no root writes: what it
/// was called with, never what the card finds in its buffers. A dispatch gets none.
pub(crate) fn call(kind: u32, max: u32, counted: bool) -> String {
    if session().is_none() {
        return String::new();
    }
    call_word(kind, max, counted)
}

fn call_word(kind: u32, max: u32, counted: bool) -> String {
    let op = match kind {
        0 => "draw",
        1 => "indexed",
        crate::indirect::MESH => "mesh",
        _ => return String::new(),
    };
    format!(" city69i={op},{max},{}", u8::from(counted))
}

/// A graphics command's fields from its marker. `None`: another command, `Some(None)`: a marker
/// without exactly the words its kind has.
fn parse(text: &str) -> Option<Option<Row<'_>>> {
    let mut words = text.split_ascii_whitespace();
    let kind = words.next()?;
    if !matches!(kind, "draw" | "indexed" | "mesh" | "indirect") {
        return None;
    }
    let size = words.clone().next().unwrap_or("");
    let (mut mark, mut call, mut extra, mut dispatch) = (None, None, false, false);
    for word in words {
        let (slot, v) = if let Some(v) = word.strip_prefix("city69=") {
            (&mut mark, v)
        } else if let Some(v) = word.strip_prefix("city69i=") {
            (&mut call, v)
        } else {
            dispatch |= kind == "indirect" && word == "kind=2";
            continue;
        };
        extra |= slot.replace(v).is_some();
    }
    if dispatch && mark.is_none() && call.is_none() {
        return None;
    }
    Some((|| {
        let mut m = mark?.splitn(5, ',');
        let (frame, ps, quad, verdict, guest) =
            (m.next()?, m.next()?, m.next()?, m.next()?, m.next()?);
        let empty = match (kind, call) {
            ("indirect", Some(c)) => c.split(',').nth(1)?.parse::<u32>().ok()? == 0,
            ("indirect", None) | (_, Some(_)) => return None,
            _ => size.split('x').any(|n| n == "0"),
        };
        let verdict = if empty { "empty" } else { verdict };
        (!extra).then_some(Row {
            kind,
            frame,
            ps,
            quad,
            verdict,
            guest,
            call,
        })
    })())
}

struct Row<'a> {
    kind: &'a str,
    frame: &'a str,
    ps: &'a str,
    quad: &'a str,
    verdict: &'a str,
    guest: &'a str,
    call: Option<&'a str>,
}

type Note = (String, Option<(u64, u64)>);

/// The rows of one executed list and of its guest programs, and why they cannot be trusted.
fn rows(
    batch: u64,
    notes: &[Note],
    stamps: &[u64],
    hz: u64,
) -> (String, String, Option<&'static str>) {
    let (mut draws, mut stages, mut count) = (String::new(), String::new(), 0);
    let mut bad = if hz <= 1 {
        Some("no clock")
    } else if stamps.len() != notes.len() + 1 {
        Some("commands without a time (none read back, or more than the list's timestamps)")
    } else if !stamps.is_sorted() {
        Some("times that go back")
    } else {
        None
    };
    for (i, (text, _)) in notes.iter().enumerate() {
        let Some(row) = parse(text) else { continue };
        count += 1;
        let Some(r) = row else {
            bad = bad.or(Some("a damaged marker"));
            continue;
        };
        let ticks = stamps
            .get(i..i + 2)
            .map_or(0, |s| s[1].saturating_sub(s[0]));
        let Row {
            kind,
            frame,
            ps,
            quad,
            verdict,
            guest,
            call,
        } = r;
        let _ = write!(
            draws,
            "BUNT69,{batch},{count},{frame},{kind},{ps},{quad},{verdict},{ticks},{hz}"
        );
        let _ = writeln!(
            draws,
            "{}{}",
            if call.is_some() { "," } else { "" },
            call.unwrap_or("")
        );
        let _ = writeln!(stages, "{batch},{count},{guest}");
    }
    let _ = writeln!(
        draws,
        "BUNT69END,{batch},{count},{}",
        u8::from(bad.is_none())
    );
    (draws, stages, bad)
}

struct Session {
    dir: PathBuf,
    draws: File,
    stages: File,
    saved: HashSet<String>,
    live: bool,
    /// The route ended, or a write failed: a file without its last line is refused by the reader.
    closed: bool,
    batches: u64,
}

impl Session {
    fn new(dir: PathBuf) -> std::io::Result<Self> {
        if !dir.is_absolute() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        // Never add to an earlier capture.
        std::fs::create_dir(&dir)?;
        Ok(Self {
            draws: File::create_new(dir.join("draws.csv"))?,
            stages: File::create_new(dir.join("stages.csv"))?,
            dir,
            saved: HashSet::new(),
            live: false,
            closed: false,
            batches: 0,
        })
    }

    fn keep(&mut self, key: &str, dxil: &[u8]) -> bool {
        if self.closed || self.saved.contains(key) {
            return !self.closed;
        }
        let path = self.dir.join(format!("{key}.dxil"));
        self.closed = File::create_new(path)
            .and_then(|mut f| f.write_all(dxil))
            .is_err();
        self.saved.insert(key.to_owned());
        !self.closed
    }

    fn route(&mut self, tick: u64, frame: u64, lap: u32, along_mm: u64, done: bool) {
        if self.closed {
            return;
        }
        self.live = true;
        let mut line = format!(
            "BUNT69FLY,{tick},{frame},{lap},{along_mm},{}\n",
            u8::from(done)
        );
        if done {
            let _ = writeln!(line, "BUNT69FIN,{}", self.batches);
        }
        self.closed = self.draws.write_all(line.as_bytes()).is_err() || done;
    }

    fn batch(&mut self, notes: &[Note], stamps: &[u64], hz: u64) -> Option<&'static str> {
        if !self.live || self.closed {
            return None;
        }
        self.batches += 1;
        let (draws, stages, bad) = rows(self.batches, notes, stamps, hz);
        self.closed = self.draws.write_all(draws.as_bytes()).is_err()
            || self.stages.write_all(stages.as_bytes()).is_err();
        bad
    }
}

fn session() -> Option<&'static Mutex<Session>> {
    static RUN: OnceLock<Option<Mutex<Session>>> = OnceLock::new();
    RUN.get_or_init(|| {
        let dir = std::env::var_os("BUNT_CITY69")?;
        if !(crate::host::dred_on() && crate::host::timing_run()) {
            tracing::error!("city screen: BUNT_CITY69 needs BUNT_D3D12_DRED=1 and BUNT_GPU_TIMING=1, nothing is captured");
            return None;
        }
        Session::new(dir.into())
            .inspect_err(|e| tracing::error!(error = %e, "city screen: BUNT_CITY69 must name a new absolute folder"))
            .ok()
            .map(Mutex::new)
    })
    .as_ref()
}

fn with<T>(f: impl FnOnce(&mut Session) -> T) -> Option<T> {
    session()?.lock().ok().map(|mut s| f(&mut s))
}

/// The drive's route after each update of it: it opens and closes the capture.
pub fn route(tick: u64, frame: u64, lap: u32, along_mm: u64, done: bool) {
    with(|s| s.route(tick, frame, lap, along_mm, done));
}

/// A list the card finished: its markers and the time at each and at its end.
pub(crate) fn finished(notes: &[Note], stamps: &[u64], hz: u64) {
    if let Some(Some(why)) = with(|s| s.batch(notes, stamps, hz)) {
        static FIRST: std::sync::Once = std::sync::Once::new();
        FIRST.call_once(|| {
            tracing::error!(
                why,
                commands = notes.len(),
                "city screen: a list was refused, so is the capture"
            )
        });
    }
}

fn sha256(data: &[u8]) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let (len, mut out) = (u32::try_from(data.len()).ok()?, [0u8; 32]);
    // SAFETY: Windows' own SHA-256 handle, no key, live slices of the lengths given.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            len,
            out.as_mut_ptr(),
            32,
        )
    };
    (status >= 0).then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

fn save(dxil: &[u8]) -> Option<String> {
    let key = sha256(dxil)?;
    with(|s| s.keep(&key, dxil))?.then_some(key)
}

#[cfg(test)]
#[path = "city_screen/tests.rs"]
mod tests;
