//! The blobs of all pipelines in one file, read once into memory
//! (`JAXE_PIPELINE_PACK=1`, off by default).
//!
//! On AMD a blob is about 1 KB, and a cache has some 94,000 of them, each a file
//! of its own. A pipeline first drawn in play opened and read its file then, on
//! the thread that waited. With a pack it is a look into memory.
//!
//! The small files stay what counts. The pack is a copy of them that can be
//! thrown away at any time, and whatever it does not have, or has damaged, comes
//! from the small file as before:
//! - [`head`] binds it to a card and its driver. One of another is thrown away
//!   whole, as the host would refuse its blobs one by one.
//! - Each record has a check over its name and its bytes ([`check`]), looked at
//!   each time it is used. So a flipped bit costs a read, and never gives a
//!   pipeline another one's blob.
//! - It is only ever added to at its end. A kill, a full disk or a power cut can
//!   leave a torn record there. The next start reads up to the last whole one and
//!   writes on from it.
//! - It is thrown away with the small files: *Fix Shaders* moves the folder that
//!   has both, *Repair Pipelines* deletes it, and with no small files left there
//!   is no pack ([`Store::open`]). A new translation has new names. The old ones
//!   are left out at the next [`Store::tidy`].
//!
//! One program writes at a time, the first to ask for it. Another one beside it
//! reads what is there and adds nothing.
//!
//! Reading and writing are never on a thread that draws, and such a thread waits
//! for none that does ([`Store::get`]): it reads the small file then. The reading
//! has a thread of its own with a low priority at the disk, and a start does not
//! wait for it: until it is done, blobs come from their files. New blobs go in
//! behind their small file, on the thread that writes those (`super::send`).
//!
//! What it holds is for the whole run, so it is off on a PC with little memory
//! ([`budget`]), and it is given back when memory runs short ([`Store::let_go`]).

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard};

/// A pipeline's name (`super::name`), its 32 hex digits as bytes.
pub(super) type Name = [u8; 16];

const MAGIC: &[u8; 8] = bunt_names::old!(b"BUNTPSO1");
/// The magic, the identity, their check and eight zeros.
const HEAD: usize = 64;
const MARK: &[u8; 4] = b"BLOB";
/// A record before its bytes: the mark, their number, the name and the check.
const FRAME: usize = 4 + 4 + 16 + 16;
/// The largest blob taken ([`takes`]). AMD's are about 1 KB. NVIDIA's hold the program, some
/// 170 KB each and 17 GB in all, and stay in their files.
const MOST_BLOB: usize = 16 << 10;
/// What an entry takes beside its bytes: its place in the index, with the room
/// the index keeps free.
const ENTRY: usize = 64;

/// Whether a blob is of a size for a pack.
pub(super) fn takes(blob: &[u8]) -> bool {
    (1..=MOST_BLOB).contains(&blob.len())
}

pub(super) fn name_of(hex: &str) -> Option<Name> {
    // (The parser alone takes a sign as well.)
    (hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u128::from_str_radix(hex, 16).ok())
        .flatten()
        .map(u128::to_be_bytes)
}

/// What `JAXE_PIPELINE_PACK` asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Size {
    /// `1`: as much as the PC's memory allows.
    ByMemory,
    /// A number of MB, whatever the PC has.
    Mb(usize),
}

/// The setting's text. Anything else than `1` or 16 to 1024 is off.
pub(super) fn size(text: &str) -> Option<Size> {
    match text.trim().parse() {
        Ok(1) => Some(Size::ByMemory),
        Ok(mb) if (16..=1024).contains(&mb) => Some(Size::Mb(mb)),
        _ => None,
    }
}

/// How much memory the pack may hold on a PC with `ram` bytes, the file as well.
/// 94,000 blobs of AMD's size take some 100 MB. None with less than 24 GB, unless a
/// size was asked for: that is nothing to take from a game that fills the memory.
pub(super) fn budget(size: Size, ram: u64) -> usize {
    match size {
        Size::Mb(mb) => mb << 20,
        // (Windows reports a little less than what is built in.)
        Size::ByMemory if ram >= 23 << 30 => 256 << 20,
        Size::ByMemory => 0,
    }
}

fn head(identity: &[u8; 32]) -> [u8; HEAD] {
    let mut head = [0; HEAD];
    head[..8].copy_from_slice(MAGIC);
    head[8..40].copy_from_slice(identity);
    let sum = blake3::hash(&head[..40]);
    head[40..56].copy_from_slice(&sum.as_bytes()[..16]);
    head
}

/// Over the name as well: a record whose name was damaged must not pass for the
/// blob of another pipeline.
fn check(name: &Name, blob: &[u8]) -> [u8; 16] {
    let mut hash = blake3::Hasher::new();
    hash.update(name);
    hash.update(&(blob.len() as u64).to_le_bytes());
    hash.update(blob);
    let mut sum = [0; 16];
    sum.copy_from_slice(&hash.finalize().as_bytes()[..16]);
    sum
}

fn record(name: &Name, blob: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FRAME + blob.len());
    bytes.extend_from_slice(MARK);
    bytes.extend_from_slice(&(blob.len() as u32).to_le_bytes());
    bytes.extend_from_slice(name);
    bytes.extend_from_slice(&check(name, blob));
    bytes.extend_from_slice(blob);
    bytes
}

/// One blob in the bytes read at the start.
struct Slot {
    /// Where its record begins.
    at: usize,
    len: usize,
    /// Asked for in this run: of a pipeline that there still is.
    seen: AtomicBool,
    /// Damaged, or refused by the host.
    bad: AtomicBool,
}

/// The records of `data` from `at` on, the later of two with one name, and where
/// the last whole one ends, or the last that `budget` has room for with its place
/// in the index. Only the frames are looked at, not the checks.
fn index(data: &[u8], mut at: usize, budget: usize, into: &mut HashMap<Name, Slot>) -> usize {
    while let Some(frame) = data.get(at..at + FRAME) {
        let len = u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]) as usize;
        if &frame[..4] != MARK || len == 0 || len > MOST_BLOB || data.len() - at - FRAME < len {
            break;
        }
        if at + FRAME + len + (into.len() + 1) * ENTRY > budget {
            break;
        }
        let mut name = [0; 16];
        name.copy_from_slice(&frame[8..24]);
        let slot = Slot {
            at,
            len,
            seen: AtomicBool::new(false),
            bad: AtomicBool::new(false),
        };
        into.insert(name, slot);
        at += FRAME + len;
    }
    at
}

/// The one writer of the file, the file's length and the records in it.
struct Writer {
    file: File,
    len: u64,
    records: u64,
}

impl Writer {
    /// Opens the pack at `path` to be added to, behind its last whole record. An
    /// error if another program has it so.
    fn open(path: &Path, identity: &[u8; 32]) -> io::Result<Writer> {
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Readers may read and a tidy one may be put in its place. No other writer.
            options.share_mode(1 | 4);
        }
        let mut file = options.open(path)?;
        #[cfg(not(windows))]
        file.try_lock()?;
        let len = file.metadata()?.len();
        let mut found = [0; HEAD];
        let ours = head(identity);
        let is_ours = len >= HEAD as u64 && file.read_exact(&mut found).is_ok() && found == ours;
        let (whole, records) = if is_ours {
            // Another program can have added to it since this one read it, so what
            // is whole is found out again now that nobody else can.
            let mut frames = io::BufReader::with_capacity(1 << 20, &file);
            whole_records(&mut frames, len)?
        } else {
            file.set_len(0)?;
            file.rewind()?;
            file.write_all(&ours)?;
            (HEAD as u64, 0)
        };
        if whole != len {
            file.set_len(whole)?;
        }
        file.seek(SeekFrom::Start(whole))?;
        Ok(Writer {
            file,
            len: whole,
            records,
        })
    }

    /// Adds a record, whole or not at all.
    fn add(&mut self, record: &[u8]) -> io::Result<()> {
        if let Err(e) = self.file.write_all(record) {
            // If this fails too, the next opening finds the torn end.
            let _ = self.file.set_len(self.len);
            return Err(e);
        }
        self.len += record.len() as u64;
        self.records += 1;
        Ok(())
    }

    /// The memory its file takes at the next start.
    fn held(&self) -> u64 {
        self.len + self.records * ENTRY as u64
    }
}

/// Where the last whole record of a file of `len` bytes ends, and how many there
/// are, read from behind its head. As [`index`], without the blobs.
fn whole_records(input: &mut (impl Read + Seek), len: u64) -> io::Result<(u64, u64)> {
    let (mut at, mut records) = (HEAD as u64, 0);
    let mut frame = [0; FRAME];
    while at + FRAME as u64 <= len {
        input.read_exact(&mut frame)?;
        let size = u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]);
        let end = at + FRAME as u64 + u64::from(size);
        if &frame[..4] != MARK || size == 0 || size as usize > MOST_BLOB || end > len {
            break;
        }
        input.seek_relative(i64::from(size))?;
        (at, records) = (end, records + 1);
    }
    Ok((at, records))
}

/// Blobs of this run that the bytes read at the start do not have.
#[derive(Default)]
struct Fresh {
    blobs: HashMap<Name, Arc<[u8]>>,
    /// Their bytes with [`ENTRY`] each.
    bytes: usize,
}

/// What the pack did, for the log.
#[derive(Default)]
pub(super) struct Counts {
    pub(super) given: AtomicU64,
    pub(super) damaged: AtomicU64,
    pub(super) refused: AtomicU64,
    pub(super) added: AtomicU64,
    /// Not taken, as the memory allowed is used up.
    pub(super) over: AtomicU64,
}

/// What was read at the start.
#[derive(Default)]
struct Loaded {
    data: Vec<u8>,
    index: HashMap<Name, Slot>,
}

impl Loaded {
    fn bytes(&self) -> usize {
        self.data.len() + self.index.len() * ENTRY
    }

    /// The record's check and its blob.
    fn record(&self, slot: &Slot) -> (&[u8], &[u8]) {
        let record = &self.data[slot.at..slot.at + FRAME + slot.len];
        (&record[24..FRAME], &record[FRAME..])
    }
}

pub(super) struct Store {
    path: PathBuf,
    identity: [u8; 32],
    budget: usize,
    /// Written once more only to be given back ([`Store::let_go`]).
    loaded: RwLock<Loaded>,
    fresh: Mutex<Fresh>,
    /// Asked for, with a small file and not in here.
    missing: Mutex<HashSet<Name>>,
    writer: Mutex<WriterState>,
    /// The host refuses what is in here: another driver than the pack says.
    distrusted: AtomicBool,
    /// Its memory was given back. It has nothing and takes nothing.
    gone: AtomicBool,
    pub(super) counts: Counts,
}

enum WriterState {
    /// Not asked for yet.
    Closed,
    Open(Writer),
    /// Another program writes, or a write failed. Nothing is added in this run.
    Off,
}

/// Refusals of blobs from the pack, with none taken, after which it is given up.
const DISTRUST: u64 = 16;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads at most `most` bytes of the file, behind other programs' and the title's
/// own reads.
fn read_low(path: &Path, most: usize) -> io::Result<Vec<u8>> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1 | 2 | 4);
    }
    let file = options.open(path)?;
    match low_priority(&file) {
        Ok(()) => tracing::info!("pipeline pack: read with a low priority at the disk"),
        Err(error) => {
            tracing::info!(%error, "pipeline pack: read with the usual priority at the disk, the low one is refused");
        }
    }
    let len = file.metadata()?.len().min(most as u64);
    let mut data = Vec::new();
    // (No memory for it is no reason to end the start.)
    data.try_reserve_exact(len as usize)?;
    file.take(len).read_to_end(&mut data)?;
    Ok(data)
}

/// The driver's structure behind it wants a place of eight bytes, which Windows'
/// own header for this one does not say. At any other place it is refused.
#[cfg(windows)]
#[repr(C, align(8))]
struct Hint(windows_sys::Win32::Storage::FileSystem::FILE_IO_PRIORITY_HINT_INFO);

#[cfg(windows)]
fn low_priority(file: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_IO_PRIORITY_HINT_INFO, FileIoPriorityHintInfo, IoPriorityHintLow,
        SetFileInformationByHandle,
    };
    let hint = Hint(FILE_IO_PRIORITY_HINT_INFO {
        PriorityHint: IoPriorityHintLow,
    });
    // SAFETY: an open file and a structure of the size given. A refusal only leaves
    // the usual priority.
    let set = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileIoPriorityHintInfo,
            (&raw const hint.0).cast(),
            size_of_val(&hint.0) as u32,
        )
    };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(not(windows))]
fn low_priority(_: &File) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Whether the folder of small files has any.
fn has_small_files(blobs: &Path) -> bool {
    fs::read_dir(blobs).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| fs::read_dir(entry.path()).is_ok_and(|mut files| files.next().is_some()))
    })
}

/// The pack beside the folder of small files.
pub(super) fn path_of(blobs: &Path) -> PathBuf {
    blobs.with_extension("pack")
}

impl Store {
    /// The pack of the small files in `blobs`, for the card and driver of
    /// `identity`. It opens whatever it finds. What is of no use counts as empty,
    /// and the first blob added begins a new one.
    pub(super) fn open(blobs: &Path, identity: [u8; 32], budget: usize) -> Store {
        let path = path_of(blobs);
        let mut data = Vec::new();
        let mut writer = WriterState::Closed;
        if !has_small_files(blobs) {
            // They were cleared, and the pack is a copy of them.
            let _ = fs::remove_file(&path);
        } else {
            match read_low(&path, budget) {
                Ok(bytes) if bytes.starts_with(&head(&identity)) => data = bytes,
                // Another card, driver or format: written anew.
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    // It is there and cannot be read, so it is not to be written over.
                    tracing::warn!(%error, "pipeline pack: not readable, the small files are used");
                    writer = WriterState::Off;
                }
            }
        }
        let mut slots = HashMap::new();
        if !data.is_empty() {
            let whole = index(&data, HEAD, budget, &mut slots);
            data.truncate(whole);
        }
        Store {
            path,
            identity,
            budget,
            loaded: RwLock::new(Loaded { data, index: slots }),
            fresh: Mutex::default(),
            missing: Mutex::default(),
            writer: Mutex::new(writer),
            distrusted: AtomicBool::new(false),
            gone: AtomicBool::new(false),
            counts: Counts::default(),
        }
    }

    fn loaded(&self) -> RwLockReadGuard<'_, Loaded> {
        self.loaded.read().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn entries(&self) -> usize {
        self.loaded().index.len() + lock(&self.fresh).blobs.len()
    }

    /// The memory it holds.
    pub(super) fn bytes(&self) -> usize {
        self.loaded().bytes() + lock(&self.fresh).bytes
    }

    fn slot<'a>(&self, loaded: &'a Loaded, name: &Name) -> Option<&'a Slot> {
        let slot = loaded.index.get(name)?;
        slot.seen.store(true, Relaxed);
        (!slot.bad.load(Relaxed) && !self.distrusted.load(Relaxed)).then_some(slot)
    }

    /// The blob of the pipeline `name`, its check looked at. On the thread that
    /// draws, so it waits for nobody: a slow thread, or one of low priority, can
    /// have the blobs of this run while it adds to them. The small file is read then.
    pub(super) fn get(&self, name: &Name) -> Option<Arc<[u8]>> {
        // (Held only by [`Store::let_go`].)
        if let Ok(loaded) = self.loaded.try_read()
            && let Some(slot) = self.slot(&loaded, name)
        {
            let (sum, blob) = loaded.record(slot);
            if sum == check(name, blob) {
                self.counts.given.fetch_add(1, Relaxed);
                return Some(Arc::from(blob));
            }
            slot.bad.store(true, Relaxed);
            self.counts.damaged.fetch_add(1, Relaxed);
        }
        let blob = self.fresh.try_lock().ok()?.blobs.get(name)?.clone();
        self.counts.given.fetch_add(1, Relaxed);
        Some(blob)
    }

    /// Whether it has the blob of `name`. A damaged one is found by [`Store::get`].
    /// Not on a thread that draws.
    pub(super) fn has(&self, name: &Name) -> bool {
        self.slot(&self.loaded(), name).is_some() || lock(&self.fresh).blobs.contains_key(name)
    }

    /// The host refused the blob of `name` from here. On the thread that draws, as
    /// [`Store::get`]: one of this run that it cannot take out now is refused again
    /// if it is asked for again, and is replaced by what the driver makes.
    pub(super) fn refuse(&self, name: &Name) {
        self.counts.refused.fetch_add(1, Relaxed);
        if let Ok(loaded) = self.loaded.try_read()
            && let Some(slot) = loaded.index.get(name)
        {
            slot.bad.store(true, Relaxed);
        }
        if let Ok(mut fresh) = self.fresh.try_lock()
            && let Some(blob) = fresh.blobs.remove(name)
        {
            fresh.bytes -= blob.len() + ENTRY;
        }
    }

    /// Gives its memory back, for the rest of the run: how much that was. The small
    /// files serve again, and the next start has the pack as it is on disk. Not on a
    /// thread that draws.
    pub(super) fn let_go(&self) -> usize {
        let held = self.bytes();
        self.gone.store(true, Relaxed);
        // Whoever adds or tidies is done with it then.
        *lock(&self.writer) = WriterState::Off;
        *lock(&self.fresh) = Fresh::default();
        *lock(&self.missing) = HashSet::new();
        let loaded = std::mem::take(&mut *self.loaded.write().unwrap_or_else(|e| e.into_inner()));
        drop(loaded);
        held
    }

    pub(super) fn is_gone(&self) -> bool {
        self.gone.load(Relaxed)
    }

    /// The host took a blob from here, or refused one: many refused and none taken
    /// is a driver that the pack is not of, whatever it says.
    pub(super) fn judge(&self, taken: u64) {
        if taken == 0
            && self.counts.refused.load(Relaxed) >= DISTRUST
            && !self.distrusted.swap(true, Relaxed)
        {
            tracing::info!("pipeline pack: the host takes none of its blobs, it is written anew");
        }
    }

    /// The small file of `name` is there, and the pack has no copy.
    pub(super) fn missed(&self, name: Name) {
        self.remember([name]);
    }

    fn remember(&self, names: impl IntoIterator<Item = Name>) {
        // A file check or a collection can outlive let_go. Check under the
        // same lock it clears, so neither can rebuild the table afterwards.
        let mut missing = lock(&self.missing);
        if !self.is_gone() {
            missing.extend(names);
        }
    }

    /// Takes the blob of `name` in, behind the others and over an earlier one of
    /// that name. Whether it did. On the thread that writes blobs, or the one that
    /// collects them.
    pub(super) fn add(&self, name: &Name, blob: &[u8]) -> bool {
        if !takes(blob) {
            return false;
        }
        if self.get_quietly(name).is_some_and(|own| *own == *blob) {
            return false;
        }
        if self.bytes() + FRAME + blob.len() + ENTRY > self.budget {
            return self.no_room(name);
        }
        let mut writer = lock(&self.writer);
        if matches!(*writer, WriterState::Closed) {
            *writer = match Writer::open(&self.path, &self.identity) {
                Ok(open) => WriterState::Open(open),
                Err(error) => {
                    tracing::debug!(%error, "pipeline pack: another program writes it, or it cannot be written");
                    WriterState::Off
                }
            };
        }
        let WriterState::Open(open) = &mut *writer else {
            return false;
        };
        // Another program's records, or more of them than were read.
        if open.held() + (FRAME + blob.len() + ENTRY) as u64 > self.budget as u64 {
            return self.no_room(name);
        }
        if let Err(error) = open.add(&record(name, blob)) {
            tracing::warn!(%error, "pipeline pack: not written any further in this run, the small files are complete");
            *writer = WriterState::Off;
            return false;
        }
        // Before the file is let go of: a tidying in between would leave it out.
        let mut fresh = lock(&self.fresh);
        if let Some(old) = fresh.blobs.insert(*name, Arc::from(blob)) {
            fresh.bytes -= old.len() + ENTRY;
        }
        fresh.bytes += blob.len() + ENTRY;
        drop(fresh);
        // An earlier one is looked at first, and is no longer the one.
        if let Some(slot) = self.loaded().index.get(name) {
            slot.bad.store(true, Relaxed);
        }
        self.counts.added.fetch_add(1, Relaxed);
        true
    }

    /// Leaves `name` to a time when there is room: after a [`Store::tidy`].
    fn no_room(&self, name: &Name) -> bool {
        self.counts.over.fetch_add(1, Relaxed);
        self.missed(*name);
        false
    }

    /// The blob it would give now, without counting or marking.
    fn get_quietly(&self, name: &Name) -> Option<Arc<[u8]>> {
        if let Some(blob) = lock(&self.fresh).blobs.get(name) {
            return Some(blob.clone());
        }
        let loaded = self.loaded();
        let slot = loaded.index.get(name)?;
        if slot.bad.load(Relaxed) || self.distrusted.load(Relaxed) {
            return None;
        }
        let (sum, blob) = loaded.record(slot);
        (sum == check(name, blob)).then(|| Arc::from(blob))
    }

    /// Writes the pack anew with only what this run has asked for, if more than a
    /// third of it is something else: blobs of pipelines there no longer are, as
    /// after a new translation, replaced ones and damaged ones. How many bytes went.
    ///
    /// Not every pipeline is asked for at a start: a compute one that no earlier run
    /// used is not, and without the stored shaders hardly any is. What is left out
    /// by mistake costs one read of its small file and is taken in again. But a run
    /// that asked for far less than is in here says nothing of the rest, and leaves
    /// it all.
    ///
    /// `stop` ends it before the exchange, with the pack as it was.
    pub(super) fn tidy(&self, stop: impl Fn() -> bool) -> io::Result<u64> {
        let mut writer = lock(&self.writer);
        let mut kept: Vec<Name> = Vec::new();
        let mut unasked = 0;
        for (name, slot) in &self.loaded().index {
            if slot.seen.load(Relaxed) {
                kept.push(*name);
            } else {
                unasked += 1;
            }
        }
        // Only taken out under the lock: a worker can wait for it.
        let mut live: Vec<(Name, Arc<[u8]>)> = {
            let fresh = lock(&self.fresh);
            let blobs = fresh.blobs.iter();
            blobs.map(|(name, blob)| (*name, blob.clone())).collect()
        };
        let asked = kept.len() + live.len() + self.missing();
        if stop() || self.is_gone() || unasked > 2 * asked {
            return Ok(0);
        }
        if matches!(*writer, WriterState::Closed) && self.path.exists() {
            *writer = WriterState::Open(Writer::open(&self.path, &self.identity)?);
        }
        let WriterState::Open(open) = &*writer else {
            return Ok(0);
        };
        let new: HashSet<Name> = live.iter().map(|(name, _)| *name).collect();
        kept.retain(|name| !new.contains(name));
        live.extend(
            kept.into_iter()
                .filter_map(|n| Some((n, self.get_quietly(&n)?))),
        );
        let size: u64 = live
            .iter()
            .map(|(_, blob)| (FRAME + blob.len()) as u64)
            .sum();
        let before = open.len;
        if (before - HEAD as u64).saturating_sub(size) * 3 <= before {
            return Ok(0);
        }
        let new = self.path.with_extension("pack.new");
        let written = (|| {
            let mut options = File::options();
            options.write(true).create(true).truncate(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(0);
            }
            // (At the usual priority: whoever has a new blob waits for this.)
            let file = options.open(&new)?;
            let mut out = io::BufWriter::with_capacity(1 << 20, file);
            out.write_all(&head(&self.identity))?;
            for (name, blob) in &live {
                if stop() || self.is_gone() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                out.write_all(&record(name, blob))?;
            }
            out.into_inner()?.sync_data()
        })();
        // The world or shutdown may have arrived during the final write.
        if written.is_ok() && (stop() || self.is_gone()) {
            let _ = fs::remove_file(&new);
            return Ok(0);
        }
        // The old one is let go of only for the moment of the exchange.
        *writer = WriterState::Closed;
        let exchanged = written.and_then(|()| fs::rename(&new, &self.path));
        if exchanged.is_err() {
            let _ = fs::remove_file(&new);
        }
        *writer =
            Writer::open(&self.path, &self.identity).map_or(WriterState::Off, WriterState::Open);
        match exchanged {
            Ok(()) => Ok(before.saturating_sub(size + HEAD as u64)),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(0),
            Err(e) => Err(e),
        }
    }

    /// The pack as it is on disk now, with what is still missing. For after a
    /// [`Store::tidy`]: this one holds what was left out until it goes, and has no
    /// room. It adds nothing any more.
    pub(super) fn again(&self, blobs: &Path) -> Store {
        *lock(&self.writer) = WriterState::Off;
        let next = Store::open(blobs, self.identity, self.budget);
        *lock(&next.missing) = std::mem::take(&mut *lock(&self.missing));
        next
    }

    /// Copies the small files this run has asked for and the pack lacks, with
    /// `threads` and until `stop` says so. `read` gives a small file's blob, its
    /// check looked at. How many it took.
    pub(super) fn collect(
        &self,
        threads: usize,
        read: impl Fn(&Name) -> Option<Arc<[u8]>> + Sync,
        stop: impl Fn() -> bool + Sync,
    ) -> usize {
        let names: Vec<Name> = std::mem::take(&mut *lock(&self.missing))
            .into_iter()
            .collect();
        let (next, taken) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let work = || {
            while let Some(name) = names.get(next.fetch_add(1, Relaxed)) {
                if stop() || matches!(*lock(&self.writer), WriterState::Off) {
                    self.missed(*name);
                    return;
                }
                if let Some(blob) = read(name) {
                    taken.fetch_add(usize::from(self.add(name, &blob)), Relaxed);
                }
            }
        };
        std::thread::scope(|scope| {
            for _ in 1..threads.min(names.len()) {
                let _ = std::thread::Builder::new().spawn_scoped(scope, work);
            }
            work();
        });
        // What was not looked at is still missing.
        let left = names.into_iter().skip(next.load(Relaxed));
        self.remember(left);
        taken.into_inner()
    }

    pub(super) fn missing(&self) -> usize {
        lock(&self.missing).len()
    }
}

/// Deletes the pack of the small files in `blobs`, with what a kill can have left
/// of a new one. What cannot be deleted, and why.
pub(super) fn throw_away(blobs: &Path) -> Vec<(PathBuf, io::Error)> {
    let path = path_of(blobs);
    let mut left = Vec::new();
    for path in [path.with_extension("pack.new"), path] {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => left.push((path, e)),
            _ => {}
        }
    }
    left
}

#[cfg(test)]
mod tests;
