//! Every pipeline the title creates, kept on disk as the title described
//! it with the containers of its shaders, so that the next start can make
//! the host pipeline of each before the title creates it (`make::listed`).
//!
//! The title creates its whole set while it loads, the same in every run:
//! some 60,000 in its first seconds, before its menu (54,474 vertex and
//! pixel pipelines, its 2,682 compute, 2,829 with a mesh stage), and some
//! 23,500 after the start is pressed, about 23 s before its world's first
//! frame (21,984 of them with a mesh stage: the world's materials); tens
//! more in minutes of play. It never says which of
//! them a place in the world draws with: its own are precompiled, so it
//! creates every permutation and binds what it needs. Compiled anew the
//! second batch takes minutes (3.5 of them on 32 threads) and
//! the title gives it 23 seconds; with this list they are compiled while
//! the menu shows.
//!
//! A record is one creation: its shaders by stage and container hash, then
//! the subobjects of its stream that the graphics state reads
//! (`GraphicsState::read`), as the title passed them, with an input
//! layout's elements and names written out in place of its pointers. A
//! record replayed goes through the same reading as the title's call, so
//! the list outlives a change to how those subobjects are read, and a
//! change to the translator. A subobject type the reading newly takes is
//! not in the records written before: the runs after such a change list
//! those creations again, and the files are then to be deleted for a run
//! to write anew.
//!
//! Three files beside the pipelines' blobs. [`FILE`]: [`TAG`], then each record
//! behind its length. [`SHADERS_FILE`]: the containers the records name.
//! [`QUADS_FILE`]: the keys of the pipelines a draw asked a quad mask
//! variant of, which the title says only at the draw ([`note_quad`]). A
//! run appends what the files lack; creations are told apart by the key a
//! title pipeline has across runs (`make::key_of`: the title's bytes can
//! differ in their padding). The creating thread only puts its record
//! aside ([`note`]); the files are read and written by whoever saves
//! ([`save`]: the blobs' writer, and the end). A run's first save reads the files whole
//! and works out every record's key, on the saving thread. A file's
//! reading ends at the first record that does not read (one a kill cut
//! short), and the next append writes over it.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::core::PCSTR;

mod handover;
mod usage;
pub use handover::{Taken, take_lists};

use super::Shader;
use super::host::GraphicsState;

const FILE: &str = "created-pipelines.bin";
const TAG: &[u8; 8] = b"VICPSOS1";
/// The containers of the listed creations' shaders, each behind its length.
const SHADERS_FILE: &str = "created-shaders.bin";
pub(super) const SHADERS_TAG: &[u8; 8] = b"VICPSHD1";
/// The keys of the pipelines a draw asked a quad mask variant of, a line each.
const QUADS_FILE: &str = "quad-pipelines.txt";
/// The keys of pipelines actually drawn with (used), for prioritizing next run's compile order.
const USED_FILE: &str = "used-pipelines.txt";
/// Graphics pipelines actually drawn, for next run's resident startup preload.
const DRAWN_FILE: &str = "drawn-pipelines.txt";
/// Graphics pipelines in first-draw order, capped by `JAXE_PRELOAD_HOT_MAX`.
const HOT_FILE: &str = "hot-pipelines.txt";

/// The stages a record names, by their number in it.
pub(super) const STAGES: [&str; 8] = [
    "vertex",
    "pixel",
    "domain",
    "hull",
    "geometry",
    "compute",
    "amplification",
    "mesh",
];

/// The input layout's subobject type: the one whose data is pointers.
const INPUT_LAYOUT: u32 = 12;

/// One creation, taken down while the title's description is read.
pub(crate) struct Record {
    /// Per shader: its stage's number, then its container hash.
    shaders: Vec<u8>,
    count: u8,
    /// The subobjects of a stream, each as its type, its length and its
    /// data; `None` for a description that is no stream.
    state: Option<Vec<u8>>,
}

impl Record {
    pub(crate) fn new(stream: bool) -> Record {
        Record {
            shaders: Vec::new(),
            count: 0,
            state: stream.then(Vec::new),
        }
    }

    pub(crate) fn shader(&mut self, s: &Shader) {
        let (Some(stage), Ok(hash)) = (
            STAGES.iter().position(|&n| n == s.stage),
            u64::from_str_radix(&s.hash, 16),
        ) else {
            return;
        };
        self.shaders.push(stage as u8);
        self.shaders.extend_from_slice(&hash.to_le_bytes());
        self.count += 1;
    }

    /// Takes down a subobject the graphics state read.
    ///
    /// # Safety
    /// `at` points at a whole subobject of type `kind`, `size` bytes long.
    pub(crate) unsafe fn subobject(&mut self, kind: u32, at: *const u8, size: usize) {
        let Some(state) = &mut self.state else { return };
        let mut data = Vec::new();
        if kind == INPUT_LAYOUT {
            // SAFETY: an input layout's description lies at +8; its
            // elements and their names are the title's, alive for the call.
            unsafe {
                let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                if layout.pInputElementDescs.is_null() {
                    return;
                }
                let elements = std::slice::from_raw_parts(
                    layout.pInputElementDescs,
                    layout.NumElements as usize,
                );
                data.extend_from_slice(&layout.NumElements.to_le_bytes());
                for e in elements {
                    let name = CStr::from_ptr(e.SemanticName.0.cast()).to_bytes();
                    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
                    data.extend_from_slice(name);
                    for field in [
                        e.SemanticIndex,
                        e.Format.0 as u32,
                        e.InputSlot,
                        e.AlignedByteOffset,
                        e.InputSlotClass.0 as u32,
                        e.InstanceDataStepRate,
                    ] {
                        data.extend_from_slice(&field.to_le_bytes());
                    }
                }
            }
        } else {
            // SAFETY: the caller's subobject; its data begins at +4.
            data.extend_from_slice(unsafe {
                std::slice::from_raw_parts(at.add(4), size.saturating_sub(4))
            });
        }
        state.extend_from_slice(&kind.to_le_bytes());
        state.extend_from_slice(&(data.len() as u32).to_le_bytes());
        state.extend_from_slice(&data);
    }

    fn body(&self) -> Vec<u8> {
        let mut body = vec![self.count];
        body.extend_from_slice(&self.shaders);
        body.push(u8::from(self.state.is_some()));
        body.extend_from_slice(self.state.as_deref().unwrap_or_default());
        body
    }
}

/// This run's creations: their keys and their shaders' hashes, and what
/// of them is not looked up in the files yet (records by key, containers
/// by hash); and the pipelines a draw asked a quad mask variant of.
#[derive(Default)]
struct Noted {
    keys: HashSet<String>,
    fresh: Vec<(String, Vec<u8>)>,
    shaders: HashSet<String>,
    fresh_shaders: Vec<(String, Vec<u8>)>,
    quads: HashSet<String>,
    fresh_quads: Vec<String>,
    used: HashSet<String>,
    fresh_used: Vec<String>,
    drawn: HashSet<String>,
    fresh_drawn: Vec<String>,
    hots: HashSet<String>,
    fresh_hots: Vec<String>,
}

// A retry precedes keys noted during the write. First-draw order sets
// preload priority for hot pipelines.
fn retry_keys(fresh: &mut Vec<String>, mut earlier: Vec<String>) {
    if !earlier.is_empty() {
        earlier.append(fresh);
        *fresh = earlier;
    }
}

static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

/// The title created the pipeline with `key`, described by `record`, of
/// `shaders`: put aside for the next save, with the containers of its
/// shaders, if this run has not seen the key. Nothing is kept without a
/// cache folder.
pub(crate) fn note(key: &str, record: &Record, shaders: &[Arc<Shader>]) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.keys.insert(key.to_owned()) {
        noted.fresh.push((key.to_owned(), record.body()));
        for s in shaders {
            if noted.shaders.insert(s.hash.clone()) {
                noted
                    .fresh_shaders
                    .push((s.hash.clone(), s.container.clone()));
            }
        }
    }
}

/// A draw asked for the quad mask variant of the pipeline with `key`.
pub(crate) fn note_quad(key: &str) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.quads.insert(key.to_owned()) {
        noted.fresh_quads.push(key.to_owned());
    }
}

/// A pipeline was actually drawn with: record it for prioritizing next run's compile order.
pub(crate) fn note_used(key: &str) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.used.insert(key.to_owned()) {
        noted.fresh_used.push(key.to_owned());
    }
}

/// The keys of pipelines actually drawn with, for prioritizing next run's compile order.
pub(crate) fn used() -> HashSet<String> {
    read_keys(USED_FILE)
}

/// A graphics draw was bound with this pipeline.
pub(crate) fn note_drawn(key: &str) {
    note_usage(key, |noted| (&mut noted.drawn, &mut noted.fresh_drawn));
}

/// A graphics pipeline is noted once, in first-draw order.
pub(crate) fn note_hot(key: &str) {
    note_usage(key, |noted| (&mut noted.hots, &mut noted.fresh_hots));
}

fn note_usage(
    key: &str,
    pick: impl FnOnce(&mut Noted) -> (&mut HashSet<String>, &mut Vec<String>),
) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    let (known, fresh) = pick(noted);
    if known.insert(key.to_owned()) {
        fresh.push(key.to_owned());
    }
}

pub(crate) fn drawn() -> HashSet<String> {
    read_keys(DRAWN_FILE)
}

fn read_hots_ordered(path: &Path) -> Vec<String> {
    let text = usage::read(path);
    let mut seen = HashSet::new();
    text.lines()
        .map(str::trim)
        .filter(|key| !key.is_empty() && seen.insert(*key))
        .map(str::to_owned)
        .collect()
}

pub(crate) fn hots_ordered() -> Vec<String> {
    let Some(dir) = super::blobs::dir() else {
        return Vec::new();
    };
    read_hots_ordered(&dir.join(HOT_FILE))
}

fn read_keys(file: &str) -> HashSet<String> {
    let Some(dir) = super::blobs::dir() else {
        return HashSet::new();
    };
    usage::read(&dir.join(file))
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether anything waits for a save.
pub(crate) fn waiting() -> bool {
    NOTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|n| {
            !n.fresh.is_empty()
                || !n.fresh_shaders.is_empty()
                || !n.fresh_quads.is_empty()
                || !n.fresh_used.is_empty()
                || !n.fresh_drawn.is_empty()
                || !n.fresh_hots.is_empty()
        })
}

/// The files as the saves of this run know them: the keys of the list's
/// records, the hashes of the stored containers, each file's length up to
/// its last whole record, the pipelines with a quad mask variant, and
/// the pipelines actually drawn with.
struct Disk {
    keys: HashSet<String>,
    whole: u64,
    shaders: HashSet<String>,
    shaders_whole: u64,
    /// Each catalog's length when it was last read or written here, a torn
    /// record at its end included ([`changed`]).
    sizes: [u64; 2],
    quads: usage::Usage,
    used: usage::Usage,
    drawn: usage::Usage,
    hots: usage::Usage,
}

static DISK: Mutex<Option<Disk>> = Mutex::new(None);

/// Writes `bodies`, each behind its length, at `whole` of the file at
/// `path` (behind `tag` in a new file); the file's length then.
fn append(
    path: &Path,
    whole: u64,
    tag: &[u8; 8],
    bodies: &[(String, Vec<u8>)],
) -> std::io::Result<u64> {
    let mut out = Vec::new();
    if whole == 0 {
        out.extend_from_slice(tag);
    }
    for (_, body) in bodies {
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::End(0))?;
    file.write_all(&out)?;
    file.sync_data()?;
    Ok(whole + out.len() as u64)
}

// A cached zero offset after a read error could truncate a previously
// good file when the next append succeeds.
fn read_catalog(dir: &Path, name: &str) -> std::io::Result<Vec<u8>> {
    match std::fs::read(dir.join(name)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && dir.is_dir() => Ok(Vec::new()),
        result => result,
    }
}

/// Whether another program removed a catalog, put one back or cut it since: an
/// append at the length known here would then cut it short, or leave zeros
/// before the new records, which no reader gets past.
fn changed(dir: &Path, sizes: [u64; 2]) -> bool {
    [FILE, SHADERS_FILE]
        .into_iter()
        .zip(sizes)
        .any(|(name, size)| std::fs::metadata(dir.join(name)).map_or(0, |m| m.len()) != size)
}

fn read_disk(dir: &Path) -> std::io::Result<Disk> {
    let bytes = read_catalog(dir, FILE)?;
    let mut sizes = [bytes.len() as u64, 0];
    let (records, whole) = parse(&bytes);
    drop(bytes);
    let bytes = read_catalog(dir, SHADERS_FILE)?;
    sizes[1] = bytes.len() as u64;
    let mut shaders = HashSet::new();
    let shaders_whole = visit_shaders(&bytes, |hash, _| {
        shaders.insert(hash.to_hex()[..16].to_owned());
    });
    Ok(Disk {
        keys: records.iter().map(Listed::key).collect(),
        whole,
        shaders,
        shaders_whole,
        sizes,
        quads: usage::Usage::default(),
        used: usage::Usage::default(),
        drawn: usage::Usage::default(),
        hots: usage::Usage::default(),
    })
}

/// Appends what was put aside and the files lack: the containers first,
/// so that the list names no shader the store has not. How many creations
/// it wrote and how many the list holds then; `None` with no cache folder
/// or nothing put aside. What a failed write leaves unwritten is put aside
/// again.
pub(crate) fn save() -> Option<std::io::Result<(usize, usize)>> {
    let dir = super::blobs::dir()?;
    // Held over the writes: one save at a time.
    let mut disk = DISK.lock().unwrap_or_else(|e| e.into_inner());
    // Build both indexes before taking any queued records. Leave them
    // pending on error and retry the reads on the next save.
    let disk = match &mut *disk {
        Some(index) if !changed(dir, index.sizes) => index,
        slot => {
            if !waiting() {
                return None;
            }
            *slot = None;
            match read_disk(dir) {
                Ok(index) => slot.insert(index),
                Err(e) => return Some(Err(e)),
            }
        }
    };
    let (fresh, fresh_shaders, mut new_quads, mut new_used, mut new_drawn, mut new_hots) = {
        let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        let noted = noted.as_mut()?;
        (
            std::mem::take(&mut noted.fresh),
            std::mem::take(&mut noted.fresh_shaders),
            std::mem::take(&mut noted.fresh_quads),
            std::mem::take(&mut noted.fresh_used),
            std::mem::take(&mut noted.fresh_drawn),
            std::mem::take(&mut noted.fresh_hots),
        )
    };
    if [
        fresh.is_empty(),
        fresh_shaders.is_empty(),
        new_quads.is_empty(),
        new_used.is_empty(),
        new_drawn.is_empty(),
        new_hots.is_empty(),
    ]
    .into_iter()
    .all(|empty| empty)
    {
        return None;
    }
    let new_shaders: Vec<_> = fresh_shaders
        .into_iter()
        .filter(|(hash, _)| !disk.shaders.contains(hash))
        .collect();
    let new: Vec<_> = fresh
        .into_iter()
        .filter(|(key, _)| !disk.keys.contains(key))
        .collect();
    let put_back = |new_shaders,
                    new,
                    new_quads: Vec<String>,
                    new_used: Vec<String>,
                    new_drawn: Vec<String>,
                    new_hots: Vec<String>| {
        if let Some(noted) = NOTED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            noted.fresh_shaders.extend::<Vec<_>>(new_shaders);
            noted.fresh.extend::<Vec<_>>(new);
            retry_keys(&mut noted.fresh_quads, new_quads);
            retry_keys(&mut noted.fresh_used, new_used);
            retry_keys(&mut noted.fresh_drawn, new_drawn);
            retry_keys(&mut noted.fresh_hots, new_hots);
        }
    };
    if !new_shaders.is_empty() {
        match append(
            &dir.join(SHADERS_FILE),
            disk.shaders_whole,
            SHADERS_TAG,
            &new_shaders,
        ) {
            Ok(whole) => {
                disk.shaders_whole = whole;
                disk.sizes[1] = whole;
                disk.shaders
                    .extend(new_shaders.into_iter().map(|(hash, _)| hash));
            }
            Err(e) => {
                put_back(new_shaders, new, new_quads, new_used, new_drawn, new_hots);
                return Some(Err(e));
            }
        }
    }
    if !new.is_empty() {
        match append(&dir.join(FILE), disk.whole, TAG, &new) {
            Ok(whole) => {
                disk.whole = whole;
                disk.sizes[0] = whole;
            }
            Err(e) => {
                put_back(Vec::new(), new, new_quads, new_used, new_drawn, new_hots);
                return Some(Err(e));
            }
        }
    }
    let count = new.len();
    disk.keys.extend(new.into_iter().map(|(key, _)| key));
    // The four lists are independent once binary records have landed.
    // Always try each one, even when an earlier file stays locked. Keep
    // the first error and retry only undrained keys before newer notes.
    let mut saved = Ok(());
    for (usage, file, keys) in [
        (&mut disk.quads, QUADS_FILE, &mut new_quads),
        (&mut disk.used, USED_FILE, &mut new_used),
        (&mut disk.drawn, DRAWN_FILE, &mut new_drawn),
        (&mut disk.hots, HOT_FILE, &mut new_hots),
    ] {
        saved = saved.and(usage.append(&dir.join(file), keys));
    }
    if let Err(e) = saved {
        put_back(
            Vec::new(),
            Vec::new(),
            new_quads,
            new_used,
            new_drawn,
            new_hots,
        );
        return Some(Err(e));
    }
    Some(Ok((count, disk.keys.len())))
}

/// Visit only complete records, hashing each container once from its actual bytes.
fn visit_shaders<'a>(bytes: &'a [u8], mut visit: impl FnMut(blake3::Hash, &'a [u8])) -> u64 {
    if !bytes.starts_with(SHADERS_TAG) {
        return 0;
    }
    let mut at = Reader(&bytes[SHADERS_TAG.len()..]);
    let mut whole = SHADERS_TAG.len();
    while let Some(container) = at.u32().and_then(|len| at.bytes(len as usize)) {
        whole += 4 + container.len();
        visit(blake3::hash(container), container);
    }
    whole as u64
}

pub(crate) fn container_bytes() -> Vec<u8> {
    super::blobs::dir()
        .and_then(|dir| std::fs::read(dir.join(SHADERS_FILE)).ok())
        .unwrap_or_default()
}

/// The listed thread owns this index. Many recipes name the same shader: a
/// repeat should neither hash its bytes again nor contend with live creations.
pub(crate) struct ListedShaders<'a>(HashMap<String, (blake3::Hash, &'a [u8], Option<Arc<Shader>>)>);

impl<'a> ListedShaders<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        let mut entries = HashMap::new();
        visit_shaders(bytes, |full, container| {
            entries.insert(full.to_hex()[..16].to_owned(), (full, container, None));
        });
        Self(entries)
    }

    pub(crate) fn resolve(&mut self, stage: &'static str, short: &str) -> Option<Arc<Shader>> {
        let (full, bytes, held) = self.0.get_mut(short)?;
        Some(
            held.get_or_insert_with(|| super::shader_hashed(stage, bytes, *full))
                .clone(),
        )
    }
}

/// The keys of the pipelines a draw of some run asked a quad mask variant
/// of.
pub(crate) fn quads() -> HashSet<String> {
    read_keys(QUADS_FILE)
}

/// One creation read back from the file.
pub(crate) struct Listed {
    /// Stage and container hash, as `Shader` has them.
    pub(crate) shaders: Vec<(&'static str, String)>,
    /// A stream's subobjects, type and data; `None` if it was no stream.
    pub(super) state: Option<Vec<(u32, Vec<u8>)>>,
}

/// One decoded record, ready for prioritization and submission to the workers.
pub(super) struct Prepared {
    pub shaders: Vec<(&'static str, String)>,
    pub graphics: Option<Box<GraphicsState>>,
    pub key: String,
}

impl Listed {
    /// The graphics state the title's call made of these subobjects.
    pub(crate) fn graphics(&self) -> Option<Box<GraphicsState>> {
        let state = self.state.as_ref()?;
        let mut graphics = Box::new(GraphicsState::default());
        for (kind, data) in state {
            if *kind == INPUT_LAYOUT {
                let Some((names, elements)) = input_layout(data) else {
                    continue;
                };
                let layout = D3D12_INPUT_LAYOUT_DESC {
                    pInputElementDescs: elements.as_ptr(),
                    NumElements: elements.len() as u32,
                };
                let mut subobject = [0u64; 3];
                subobject[0] = u64::from(*kind);
                // SAFETY: the layout fits at +8 of the 24 bytes; the state
                // copies the elements and their names (`names` and
                // `elements` live until after the call).
                unsafe {
                    subobject
                        .as_mut_ptr()
                        .cast::<u8>()
                        .add(8)
                        .cast::<D3D12_INPUT_LAYOUT_DESC>()
                        .write_unaligned(layout);
                    graphics.read(*kind, subobject.as_ptr().cast());
                }
                drop(names);
            } else {
                // The type, then the data as the title had it at +4; the
                // room of the largest subobject, so a short record reads
                // zeros.
                let mut subobject = [0u8; 4 + 336];
                subobject[..4].copy_from_slice(&kind.to_le_bytes());
                let len = data.len().min(336);
                subobject[4..4 + len].copy_from_slice(&data[..len]);
                // SAFETY: a whole subobject of any type the state reads.
                unsafe { graphics.read(*kind, subobject.as_ptr()) };
            }
        }
        Some(graphics)
    }

    /// The key the title pipeline has across runs (`make::key_of`).
    pub(crate) fn key(&self) -> String {
        self.key_with(self.graphics().as_deref())
    }

    fn key_with(&self, graphics: Option<&GraphicsState>) -> String {
        super::make::key_of(
            self.shaders
                .iter()
                .map(|(stage, hash)| (*stage, hash.as_str())),
            graphics,
        )
    }

    pub(super) fn prepare(self) -> Prepared {
        let graphics = self.graphics();
        let key = self.key_with(graphics.as_deref());
        Prepared {
            shaders: self.shaders,
            graphics,
            key,
        }
    }
}

/// Reconstructing the graphics state and formatting it for the key is expensive.
/// Do it once per record, outside the sort, and reuse both when queueing it.
pub(super) fn prepare_list(list: Vec<Listed>, used: &HashSet<String>) -> Vec<Prepared> {
    let mut prepared: Vec<_> = list.into_iter().map(Listed::prepare).collect();
    let known = super::known::drawn::on();
    if !used.is_empty() || known {
        prepared.sort_by_key(|p| match &p.key {
            key if used.contains(key) => 0,
            key if known && super::known::drawn::listed(key) => 1,
            _ => 2,
        });
    }
    prepared
}

/// An input layout's names and elements from a record's data.
fn input_layout(data: &[u8]) -> Option<(Vec<CString>, Vec<D3D12_INPUT_ELEMENT_DESC>)> {
    let mut at = Reader(data);
    let count = at.u32()?;
    let mut names = Vec::new();
    let mut fields = Vec::new();
    for _ in 0..count {
        let len = at.u32()? as usize;
        names.push(CString::new(at.bytes(len)?).ok()?);
        fields.push([
            at.u32()?,
            at.u32()?,
            at.u32()?,
            at.u32()?,
            at.u32()?,
            at.u32()?,
        ]);
    }
    let elements = names
        .iter()
        .zip(fields)
        .map(|(name, f)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(name.as_ptr().cast()),
            SemanticIndex: f[0],
            Format: DXGI_FORMAT(f[1] as i32),
            InputSlot: f[2],
            AlignedByteOffset: f[3],
            InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
            InstanceDataStepRate: f[5],
        })
        .collect();
    Some((names, elements))
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes(4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.bytes(8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_le_bytes)
    }
}

/// One record's body.
fn listed(body: &[u8]) -> Option<Listed> {
    let mut at = Reader(body);
    let mut shaders = Vec::new();
    for _ in 0..at.u8()? {
        let stage = *STAGES.get(usize::from(at.u8()?))?;
        shaders.push((stage, format!("{:016x}", at.u64()?)));
    }
    let state = match at.u8()? {
        0 => None,
        _ => Some(subobjects(at.0)?),
    };
    Some(Listed { shaders, state })
}

/// A record's subobjects, type and data, of their bytes in it.
pub(super) fn subobjects(bytes: &[u8]) -> Option<Vec<(u32, Vec<u8>)>> {
    let mut at = Reader(bytes);
    let mut state = Vec::new();
    while !at.0.is_empty() {
        let kind = at.u32()?;
        let len = at.u32()? as usize;
        state.push((kind, at.bytes(len)?.to_vec()));
    }
    Some(state)
}

/// Those bytes with nothing in them but what the graphics state reads: the unused
/// bytes of the title's structures have what was in its memory.
pub(super) fn plain_state(subobjects: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut state = Vec::new();
    for (kind, data) in subobjects {
        let mut data = data.clone();
        let size = match kind {
            8 => size_of::<D3D12_BLEND_DESC>(),
            9 | 13 | 14 | 16 => 4,
            10 => size_of::<D3D12_RASTERIZER_DESC>(),
            11 => size_of::<D3D12_DEPTH_STENCIL_DESC>(),
            15 => size_of::<D3D12_RT_FORMAT_ARRAY>(),
            17 => size_of::<DXGI_SAMPLE_DESC>(),
            21 => size_of::<D3D12_DEPTH_STENCIL_DESC1>(),
            &INPUT_LAYOUT => {
                let mut at = Reader(&data);
                let names = at.u32().unwrap_or_default();
                for _ in 0..names {
                    let len = at.u32().unwrap_or_default() as usize;
                    let _ = at.bytes(len).and(at.bytes(24));
                }
                data.len() - at.0.len()
            }
            _ => continue,
        };
        data.resize(size, 0);
        let unused: &[std::ops::Range<usize>] = match kind {
            // Behind the write mask of each of the eight targets.
            8 => &std::array::from_fn::<_, 8, _>(|i| 8 + 40 * i + 37..8 + 40 * i + 40),
            // Behind the two stencil masks.
            11 | 21 => &[18..20],
            _ => &[],
        };
        for range in unused {
            data[range.clone()].fill(0);
        }
        state.extend_from_slice(&kind.to_le_bytes());
        state.extend_from_slice(&(data.len() as u32).to_le_bytes());
        state.extend_from_slice(&data);
    }
    state
}

/// The records of a file's bytes, and the length up to the last whole one
/// (0 for a file of another tag, or none).
pub(super) fn parse(bytes: &[u8]) -> (Vec<Listed>, u64) {
    let mut records = Vec::new();
    if !bytes.starts_with(TAG) {
        return (records, 0);
    }
    let mut at = Reader(&bytes[TAG.len()..]);
    let mut whole = TAG.len();
    while let Some(record) = at
        .u32()
        .and_then(|len| Some((len, at.bytes(len as usize)?)))
        .and_then(|(len, body)| listed(body).map(|l| (len, l)))
    {
        whole += 4 + record.0 as usize;
        records.push(record.1);
    }
    (records, whole as u64)
}

/// Every creation the file holds; empty with no cache
/// folder or no file.
pub(crate) fn list() -> Vec<Listed> {
    let Some(dir) = super::blobs::dir() else {
        return Vec::new();
    };
    parse(&std::fs::read(dir.join(FILE)).unwrap_or_default()).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_list_preserves_keys_states_and_priority_order() {
        let records = || {
            (0..5)
                .map(|n| Listed {
                    shaders: vec![(
                        if n % 2 == 0 { "pixel" } else { "compute" },
                        format!("{n:016x}"),
                    )],
                    state: (n % 2 == 0).then(Vec::new),
                })
                .collect::<Vec<_>>()
        };
        let keys: Vec<_> = records().iter().map(Listed::key).collect();
        let used = HashSet::from([keys[1].clone(), keys[4].clone()]);
        for (used, order) in [(HashSet::new(), [0, 1, 2, 3, 4]), (used, [1, 4, 0, 2, 3])] {
            let prepared = prepare_list(records(), &used);
            assert_eq!(prepared.len(), keys.len());
            for (record, index) in prepared.iter().zip(order) {
                assert_eq!(record.key, keys[index]);
                assert_eq!(record.graphics.is_some(), index % 2 == 0);
                assert_eq!(record.shaders[0].1, format!("{index:016x}"));
            }
        }
    }

    #[test]
    #[ignore = "read-only timing against a populated JAXE_LIST_BENCH_DIR"]
    fn compare_pipeline_list_preparation() {
        let Some(dir) = std::env::var_os("JAXE_LIST_BENCH_DIR").map(std::path::PathBuf::from)
        else {
            return;
        };
        let bytes = std::fs::read(dir.join(FILE)).unwrap();
        let read_keys = |name| {
            std::fs::read_to_string(dir.join(name))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect::<HashSet<_>>()
        };
        let used = read_keys(USED_FILE);
        let quads = read_keys(QUADS_FILE);
        let mut old = parse(&bytes).0;
        let start = std::time::Instant::now();
        if !used.is_empty() {
            old.sort_by_key(|r| !used.contains(&r.key()));
        }
        let targets: HashSet<_> = old
            .iter()
            .filter(|r| quads.contains(&r.key()))
            .filter_map(|r| Some(r.graphics()?.target_set()))
            .collect();
        let expected: Vec<_> = old.iter().map(Listed::key).collect();
        let before = start.elapsed();
        drop(old);
        let list = parse(&bytes).0;
        let start = std::time::Instant::now();
        let prepared = prepare_list(list, &used);
        let after = start.elapsed();
        assert!(prepared.iter().map(|p| &p.key).eq(&expected));
        let actual: HashSet<_> = prepared
            .iter()
            .filter(|p| quads.contains(&p.key))
            .filter_map(|p| Some(p.graphics.as_ref()?.target_set()))
            .collect();
        assert_eq!(targets, actual);
        println!(
            "{} records, old {before:?}, prepared {after:?}",
            prepared.len()
        );
    }

    #[test]
    fn listed_shaders_share_live_creations_and_ignore_a_torn_last_record() {
        let data = b"synthetic listed shader";
        let mut file = SHADERS_TAG.to_vec();
        file.extend_from_slice(&(data.len() as u32).to_le_bytes());
        file.extend_from_slice(data);
        let whole = file.len();
        file.extend_from_slice(&12u32.to_le_bytes());
        file.push(9);
        let mut count = 0;
        assert_eq!(visit_shaders(&file, |_, _| count += 1), whole as u64);
        assert_eq!(count, 1);
        let live = super::super::shader("pixel", data);
        let mut stored = ListedShaders::new(&file);
        assert!(stored.resolve("pixel", "not in the file").is_none());
        for _ in 0..2 {
            assert!(Arc::ptr_eq(
                &live,
                &stored.resolve("pixel", &live.hash).unwrap()
            ));
        }
    }

    #[test]
    #[ignore = "requires JAXE_DRIVE_BENCH=1 and a populated JAXE_LIST_BENCH_DIR"]
    fn detached_lens_keeps_the_original_container_for_future_play() {
        let dir = std::env::var_os("JAXE_LIST_BENCH_DIR").unwrap();
        let data = std::fs::read(Path::new(&dir).join(SHADERS_FILE)).unwrap();
        let mut stored = ListedShaders::new(&data);
        let mut adjusted = 0;
        visit_shaders(&data, |full, original| {
            let hash = &full.to_hex()[..16];
            let input = crate::nodof::container(original, hash);
            if input.as_ref() == original {
                return;
            }
            adjusted += 1;
            let shader = stored.resolve("compute", hash).unwrap();
            assert_eq!(crate::nodof::container(&shader.container, hash), input);
            // The recorder writes shader.container, keyed by the original short hash.
            assert_eq!(blake3::hash(&shader.container), full);
        });
        assert!(adjusted > 0);
        println!("detached lens adjusted {adjusted} shaders without changing saved inputs");
    }

    #[test]
    fn retried_hot_keys_precede_draws_noted_during_the_save() {
        let mut noted = Noted {
            fresh_hots: vec!["later".into()],
            ..Noted::default()
        };
        retry_keys(&mut noted.fresh_hots, vec!["first".into(), "second".into()]);
        assert_eq!(noted.fresh_hots, ["first", "second", "later"]);
    }

    #[test]
    fn failed_save_retries_every_unwritten_usage_list_once() {
        // The cache directory and recorder live for the process. Give each failure a fresh one.
        const CHILD: &str = "JAXE_TEST_USAGE_RETRY";
        let files = [
            SHADERS_FILE,
            FILE,
            QUADS_FILE,
            USED_FILE,
            DRAWN_FILE,
            HOT_FILE,
        ];
        let Ok(blocked) = std::env::var(CHILD) else {
            #[cfg(not(windows))]
            let _guard = usage::TEST_SPAWN.write().unwrap();
            for name in files.into_iter().chain([
                "indexed-shaders",
                "indexed-pipelines",
                "missing-directory",
            ]) {
                let out = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "pipeline::created::tests::failed_save_retries_every_unwritten_usage_list_once",
                    ])
                    .env(CHILD, name)
                    .output()
                    .unwrap();
                let log = String::from_utf8_lossy(&out.stdout);
                assert!(
                    out.status.success() && log.contains("1 passed"),
                    "{name}: {log}"
                );
            }
            return;
        };
        let dir = std::env::temp_dir().join(format!("jaxe-usage-retry-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        super::super::use_pipeline_cache(dir.clone());
        // A temporarily unreadable catalog must keep its earlier entries.
        // Also block writes after building a good in-memory index.
        let missing_dir = blocked == "missing-directory";
        let (blocked, indexed) = match blocked.as_str() {
            "missing-directory" => (SHADERS_FILE, false),
            "indexed-shaders" => (SHADERS_FILE, true),
            "indexed-pipelines" => (FILE, true),
            name => (name, false),
        };
        assert!(files.contains(&blocked));
        let path = dir.join(blocked);
        let saved = dir.with_extension("backup");
        let binary = matches!(blocked, SHADERS_FILE | FILE);
        let mut previous = Vec::new();
        if binary {
            let old = super::super::shader("pixel", b"earlier");
            let mut recipe = Record::new(false);
            recipe.shader(&old);
            if indexed {
                note("old", &recipe, &[old]);
                save().unwrap().unwrap();
            } else {
                append(
                    &dir.join(SHADERS_FILE),
                    0,
                    SHADERS_TAG,
                    &[(old.hash.clone(), old.container.clone())],
                )
                .unwrap();
                append(&dir.join(FILE), 0, TAG, &[("old".into(), recipe.body())]).unwrap();
            }
            for name in [SHADERS_FILE, FILE] {
                previous.push((name, std::fs::read(dir.join(name)).unwrap()));
            }
            std::fs::rename(if missing_dir { &dir } else { &path }, &saved).unwrap();
        }
        let shader = super::super::shader("pixel", b"usage retry");
        let mut record = Record::new(false);
        record.shader(&shader);
        note("first", &record, &[shader]);
        note_quad("first");
        note_used("compute");
        note_used("first");
        note_drawn("first");
        note_hot("first");

        // A directory in place of a file forces an open error even with elevated permissions.
        if !missing_dir {
            std::fs::create_dir(&path).unwrap();
        }
        assert!(save().unwrap().is_err());
        assert!(waiting());
        note_hot("second");
        assert!(save().unwrap().is_err());
        if matches!(blocked, QUADS_FILE | USED_FILE | DRAWN_FILE) {
            assert_eq!(hots_ordered(), ["first", "second"]);
        }
        if binary {
            assert!(hots_ordered().is_empty());
        }
        if !missing_dir {
            std::fs::remove_dir(&path).unwrap();
        }
        if binary {
            std::fs::rename(&saved, if missing_dir { &dir } else { &path }).unwrap();
        }

        // Simulate what a short write can leave when the retry opens its
        // list. Even before saving, startup must see only complete keys.
        match blocked {
            QUADS_FILE => {
                std::fs::write(&path, "fir").unwrap();
                assert!(quads().is_empty());
            }
            USED_FILE => {
                std::fs::write(&path, "compute\nfir").unwrap();
                assert_eq!(used(), HashSet::from(["compute".to_owned()]));
            }
            DRAWN_FILE => {
                std::fs::write(&path, "fir").unwrap();
                assert!(drawn().is_empty());
            }
            HOT_FILE => {
                std::fs::write(&path, "first\nsec").unwrap();
                assert_eq!(hots_ordered(), ["first"]);
            }
            _ => {}
        }
        save().unwrap().unwrap();
        assert!(!waiting());
        assert!(save().is_none());

        // Read through the startup consumers and check for duplicated successful appends on disk.
        for (name, prefix) in previous {
            assert!(
                std::fs::read(dir.join(name)).unwrap().starts_with(&prefix),
                "catalog prefix lost on retry"
            );
        }
        assert_eq!(list().len(), if binary { 2 } else { 1 });
        let mut containers = Vec::new();
        let data = container_bytes();
        visit_shaders(&data, |_, bytes| containers.push(bytes));
        let mut expected = vec![b"usage retry".as_slice()];
        if binary {
            expected.insert(0, b"earlier".as_slice());
        }
        assert_eq!(containers, expected);
        let first = HashSet::from(["first".to_owned()]);
        assert_eq!(quads(), first);
        assert_eq!(
            used(),
            HashSet::from(["compute".to_owned(), "first".to_owned()])
        );
        assert_eq!(drawn(), first);
        assert_eq!(hots_ordered(), ["first", "second"]);
        for (name, expected) in [
            (QUADS_FILE, "first\n"),
            (USED_FILE, "compute\nfirst\n"),
            (DRAWN_FILE, "first\n"),
            (HOT_FILE, "first\nsecond\n"),
        ] {
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), expected);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Another program took a catalog away or put another in its place while
    /// this run knew its length. The cache directory lives for the process.
    #[test]
    fn a_catalog_changed_by_another_program_keeps_every_complete_record() {
        const CHILD: &str = "JAXE_TEST_CATALOG_CHANGED";
        let Ok(case) = std::env::var(CHILD) else {
            #[cfg(not(windows))]
            let _guard = usage::TEST_SPAWN.write().unwrap();
            for case in ["put back", "taken away", "untouched"] {
                let out = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "pipeline::created::tests::a_catalog_changed_by_another_program_keeps_every_complete_record",
                    ])
                    .env(CHILD, case)
                    .output()
                    .unwrap();
                let log = String::from_utf8_lossy(&out.stdout);
                assert!(
                    out.status.success() && log.contains("1 passed"),
                    "{case}: {log}"
                );
            }
            return;
        };
        let dir = std::env::temp_dir().join(format!("jaxe-catalog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        super::super::use_pipeline_cache(dir.clone());
        let create = |n: usize| {
            let shader = super::super::shader("pixel", format!("shader {n}").as_bytes());
            let mut record = Record::new(false);
            record.shader(&shader);
            note(&format!("key {n}"), &record, &[shader]);
        };
        let both = [SHADERS_FILE, FILE];
        // Five records and their shaders of an earlier run.
        (0..5).for_each(create);
        save().unwrap().unwrap();
        let earlier = both.map(|name| std::fs::read(dir.join(name)).unwrap());
        // The index of this run is of a catalog with one record.
        *DISK.lock().unwrap() = None;
        for name in both {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        create(5);
        save().unwrap().unwrap();
        assert_eq!(list().len(), 1);
        let expected = match case.as_str() {
            "put back" => {
                for (name, bytes) in both.iter().zip(&earlier) {
                    std::fs::write(dir.join(name), bytes).unwrap();
                }
                6
            }
            "taken away" => {
                for name in both {
                    std::fs::remove_file(dir.join(name)).unwrap();
                }
                1
            }
            _ => 2,
        };
        create(6);
        save().unwrap().unwrap();
        // What the next start reads.
        assert_eq!(list().len(), expected, "{case}: records");
        let bytes = container_bytes();
        let mut containers = 0;
        assert_eq!(visit_shaders(&bytes, |_, _| containers += 1), bytes.len() as u64);
        assert_eq!(containers, expected, "{case}: shaders");
        let sizes = DISK.lock().unwrap().as_ref().unwrap().sizes;
        assert!(!changed(&dir, sizes), "the next save reads both again");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn usage_key_files_append_in_first_use_order() {
        let dir = std::env::temp_dir().join(format!("jaxe-usage-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let drawn = dir.join(DRAWN_FILE);
        let hot = dir.join(HOT_FILE);
        let mut drawn_keys = usage::Usage::default();
        let mut hot_keys = usage::Usage::default();
        drawn_keys
            .append(
                &drawn,
                &mut vec!["first-drawn".into(), "second-drawn".into()],
            )
            .unwrap();
        drawn_keys
            .append(&drawn, &mut vec!["third-drawn".into()])
            .unwrap();
        hot_keys
            .append(&hot, &mut vec!["first-hot".into()])
            .unwrap();
        hot_keys
            .append(&hot, &mut vec!["second-hot".into()])
            .unwrap();
        assert_eq!(
            read_hots_ordered(&drawn),
            ["first-drawn", "second-drawn", "third-drawn"]
        );
        assert_eq!(read_hots_ordered(&hot), ["first-hot", "second-hot"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "offline timing: JAXE_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn compare_listed_shader_resolution() {
        use std::time::Instant;
        let Some(dir) = std::env::var_os("JAXE_LIST_BENCH_DIR").map(std::path::PathBuf::from)
        else {
            return;
        };
        let recipes = parse(&std::fs::read(dir.join(FILE)).unwrap()).0;
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        let mut expected = None;
        for fast in [false, true, true, false] {
            let began = Instant::now();
            let mut stored = ListedShaders::new(&bytes);
            let mut used = 0;
            let mut fingerprint = blake3::Hasher::new();
            for r in &recipes {
                for (stage, short) in &r.shaders {
                    let s = if fast {
                        stored.resolve(stage, short).unwrap()
                    } else {
                        super::super::shader(stage, stored.0.get(short).unwrap().1)
                    };
                    fingerprint.update(s.stage.as_bytes());
                    fingerprint.update(s.hash.as_bytes());
                    used += 1;
                }
            }
            let digest = fingerprint.finalize();
            assert_eq!(expected.get_or_insert(digest), &digest);
            println!(
                "listed resolver cached={fast} records={} references={used} containers={} ms={:.2}",
                recipes.len(),
                stored.0.len(),
                began.elapsed().as_secs_f64() * 1000.0
            );
        }
    }
}

pub(super) fn valid_catalog(bytes: &[u8], shaders: bool) -> bool {
    let tag = if shaders { SHADERS_TAG } else { TAG };
    let Some(rest) = bytes.strip_prefix(tag) else { return false };
    let mut at = Reader(rest);
    while !at.0.is_empty() {
        let Some(body) = at.u32().and_then(|n| at.bytes(n as usize)) else { return false };
        if shaders {
            if body.len() < 32 || !body.starts_with(b"DXBC")
                || u32::from_le_bytes(body[24..28].try_into().unwrap()) as usize != body.len() {
                return false;
            }
        } else if body.len() > 1024 * 1024 || listed(body).is_none() {
            return false;
        }
    }
    true
}
