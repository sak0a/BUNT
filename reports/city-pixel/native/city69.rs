//! Private scratch-only diagnostics. Original DRED notes and query commands stay intact.
use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
pub(crate) struct Seen {
    pub key: String,
    pub quad: bool,
    pub host: &'static str,
}

// These are the arguments passed to ExecuteIndirect, not data in a GPU buffer.
// The pinned host_signature_made uses a single argument and no root writes.
#[derive(Clone, Copy)]
pub(crate) struct Submission {
    pub op: &'static str,
    pub max: u32,
    pub counted: bool,
}

impl Submission {
    pub(crate) fn graphics(kind: u32, max: u32, counted: bool) -> Option<Self> {
        let op = match kind {
            0 => "draw",
            1 => "indexed",
            10 => "mesh",
            _ => return None,
        };
        Some(Self { op, max, counted })
    }
}

// Cross-check the typed sidecar against the original DRED ordinal. A compute
// marker has no graphics row. Unknown or damaged markers invalidate the batch.
fn indirect_marker(text: &str) -> Option<(u32, u32, bool)> {
    let mut fields = text.split_ascii_whitespace();
    let kind = fields.find_map(|s| s.strip_prefix("kind="))?.parse().ok()?;
    let max = fields.next()?.strip_prefix("max=")?.parse().ok()?;
    // The optional count label follows exec_gpu and any mesh guard.
    // Do not mistake unrelated fields appended by op_text for this label.
    fields.find(|s| s.starts_with("exec_gpu="))?;
    let mut next = fields.next();
    if next == Some("mesh_guard=1") {
        fields.next()?.strip_prefix("src_offset=")?;
        next = fields.next();
    }
    let counted = next.is_some_and(|s| s.starts_with("count="));
    Some((kind, max, counted))
}

pub(crate) struct Row {
    pub at: usize,
    pub frame: u64,
    pub kind: &'static str,
    pub seen: Seen,
    pub submission: Option<Submission>,
}

// CPU metadata only. Never infer that a null marker is authoritative.
pub(crate) fn classify(index: u32, pair: [u32; 2], width: u32) -> &'static str {
    let [stride, shift] = pair;
    if matches!(stride, 0 | 0x3fff_ffff) {
        return "marker";
    }
    if stride > 65536 || stride % 4 != 0 || !matches!(shift, 0 | 4 | 8 | 12) {
        return "metadata";
    }
    if width == 0 || width % 4 != 0 || width > 2048 {
        return "view";
    }
    if u64::from(index) * u64::from(stride) + u64::from(shift) + 4 > u64::from(width) {
        return "range";
    }
    "bounded"
}

// Successful raw SRV paths only. A null fallback never supplies a width.
std::thread_local! {
    static RAW: std::cell::Cell<Option<(usize, u32)>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn made(at: usize, dwords: u32) {
    RAW.set(dwords.checked_mul(4).map(|width| (at, width)));
}

pub(crate) fn take(at: usize) -> u32 {
    RAW.take().filter(|v| v.0 == at).map_or(0, |v| v.1)
}

struct Session {
    dir: PathBuf,
    file: File,
    saved: HashSet<String>,
    live: bool,
    dead: bool,
    last: u64,
}

impl Session {
    fn new(dir: PathBuf) -> Option<Self> {
        if !dir.is_absolute() {
            return None;
        }
        // Never reuse a previous result, cache or capture directory.
        std::fs::create_dir(&dir).ok()?;
        let file = File::create_new(dir.join("draws.csv")).ok()?;
        Some(Self {
            dir,
            file,
            saved: HashSet::new(),
            live: false,
            dead: false,
            last: 0,
        })
    }

    fn keep(&mut self, key: &str, data: &[u8]) -> bool {
        if self.dead {
            return false;
        }
        if self.saved.contains(key) {
            return true;
        }
        if File::create_new(self.dir.join(format!("{key}.dxil")))
            .and_then(|mut file| file.write_all(data))
            .is_err()
        {
            self.dead = true;
            return false;
        }
        self.saved.insert(key.to_owned());
        true
    }

    fn route(&mut self, ticks: u64, origin: u64, lap: u32, along_mm: u64, done: bool) {
        if self.dead {
            return;
        }
        self.live = true;
        self.dead = writeln!(
            self.file,
            "BUNT69FLY,{ticks},{origin},{lap},{along_mm},{}",
            u8::from(done)
        )
        .is_err();
        if done && !self.dead {
            let _ = writeln!(self.file, "BUNT69FIN,{}", self.last);
            self.dead = true;
        }
    }

    fn batch(
        &mut self,
        notes: &[(String, Option<(u64, u64)>)],
        rows: &[Row],
        stamps: &[u64],
        hz: u64,
    ) {
        if !self.live || self.dead {
            return;
        }
        let Some(batch) = self.last.checked_add(1) else {
            self.dead = true;
            return;
        };
        self.last = batch;
        self.dead = !record(&mut self.file, batch, notes, rows, stamps, hz);
    }
}
fn record(
    out: &mut impl Write,
    batch: u64,
    notes: &[(String, Option<(u64, u64)>)],
    rows: &[Row],
    stamps: &[u64],
    hz: u64,
) -> bool {
    use std::fmt::Write as _;
    let mut buffer = String::new();
    let mut valid =
        hz > 1 && stamps.len() == notes.len() + 1 && stamps.windows(2).all(|s| s[0] <= s[1]);
    let mut it = rows.iter().peekable();
    let mut count = 0;
    for (at, (text, _)) in notes.iter().enumerate() {
        let Some(kind) = text.split_ascii_whitespace().next() else {
            continue;
        };
        let expected = match kind {
            "draw" | "mesh" | "indexed" => None,
            "indirect" => match indirect_marker(text) {
                Some((2, _, _)) => continue,
                Some((op, max, counted)) => Submission::graphics(op, max, counted),
                None => None,
            },
            _ => continue,
        };
        count += 1;
        let Some(r) = it.next_if(|r| r.at == at && r.kind == kind) else {
            valid = false;
            continue;
        };
        let ticks = stamps
            .get(at..=at + 1)
            .map_or(0, |s| s[1].saturating_sub(s[0]));
        let frame = r.frame;
        let key = &r.seen.key;
        let quad = u8::from(r.seen.quad);
        let mut host = r.seen.host;
        match (kind, expected, r.submission) {
            ("indirect", Some(marker), Some(s))
                if (s.op, s.max, s.counted) == (marker.op, marker.max, marker.counted) =>
            {
                if s.max == 0 {
                    host = "empty";
                }
            }
            ("indirect", _, _) | (_, _, Some(_)) => valid = false,
            _ => {}
        }
        let _ = write!(
            buffer,
            "BUNT69,{batch},{count},{frame},{kind},{key},{quad},{host},{ticks},{hz}"
        );
        if let Some(s) = r.submission {
            let _ = write!(buffer, ",{},{},{}", s.op, s.max, u8::from(s.counted));
        }
        buffer.push('\n');
    }
    valid &= it.next().is_none();
    let _ = writeln!(buffer, "BUNT69END,{batch},{count},{}", u8::from(valid));
    out.write_all(buffer.as_bytes()).is_ok()
}

fn session() -> Option<&'static Mutex<Session>> {
    static RUN: OnceLock<Option<Mutex<Session>>> = OnceLock::new();
    RUN.get_or_init(|| {
        if !(crate::host::dred_on() && crate::host::timing_run()) {
            return None;
        }
        Session::new(std::env::var_os("JAXE_CITY69")?.into()).map(Mutex::new)
    })
    .as_ref()
}

/// The bench route owns the capture window. No extra flush or wait on the device.
pub fn route(ticks: u64, origin: u64, lap: u32, along_mm: u64, done: bool) {
    if let Some(mut s) = session().and_then(|s| s.lock().ok()) {
        s.route(ticks, origin, lap, along_mm, done);
    }
}

pub(crate) fn batch(notes: &[(String, Option<(u64, u64)>)], rows: &[Row], stamps: &[u64], hz: u64) {
    if let Some(mut s) = session().and_then(|s| s.lock().ok()) {
        s.batch(notes, rows, stamps, hz);
    }
}

pub(crate) fn save(dxil: &[u8]) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let run = session()?;
    let len = u32::try_from(dxil.len()).ok()?;
    let mut result = [0u8; 32];
    // SAFETY: Windows 10+ pseudo-handle for SHA256, no key, valid slices.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            dxil.as_ptr(),
            len,
            result.as_mut_ptr(),
            32,
        )
    };
    if status < 0 {
        return None;
    }
    let key = result
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    run.lock().ok()?.keep(&key, dxil).then_some(key)
}
