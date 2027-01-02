// One queue per cache. Keep owned bytes charged until the writer finishes them.
use super::packed;
use jaxe_pipeline::{Cache, CacheKey};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

type Job = (CacheKey, Vec<u8>, bool);

#[derive(Default, Debug)]
pub struct Stats {
    pub pending: usize,
    pub bytes: usize,
    pub accepted: usize,
    pub fallback: usize,
    pub loose_writes: usize,
    pub store_errors: usize,
}

pub struct Ledger {
    pub cache: Cache,
    tx: mpsc::SyncSender<Job>,
    stats: Arc<Mutex<Stats>>,
    handle: thread::JoinHandle<()>,
    limit: usize,
    byte_limit: usize,
}

fn persist(cache: &Cache, stats: &Mutex<Stats>, job: Job) {
    let (key, bytes, loose) = job;
    if loose {
        match cache.store(&key, &bytes) {
            Ok(()) => stats.lock().unwrap().loose_writes += 1,
            Err(_) => stats.lock().unwrap().store_errors += 1,
        }
    }
    packed::remember(key.bytes(), &bytes);
}

impl Ledger {
    pub fn start(cache: Cache, limit: usize, byte_limit: usize) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<Job>(limit);
        let stats = Arc::new(Mutex::new(Stats::default()));
        let (state, sink) = (stats.clone(), cache.clone());
        let handle = thread::Builder::new()
            .name("persistence".into())
            .spawn(move || {
                for job in rx {
                    let n = job.1.capacity();
                    persist(&sink, &state, job);
                    let mut s = state.lock().unwrap();
                    s.bytes -= n;
                    s.pending -= 1;
                }
            })?;
        Ok(Self {
            cache,
            tx,
            stats,
            handle,
            limit,
            byte_limit,
        })
    }

    pub fn send(&self, key: CacheKey, bytes: Vec<u8>, loose: bool) {
        let mut s = self.stats.lock().unwrap();
        let n = bytes.capacity();
        let mut job = (key, bytes, loose);
        if s.pending < self.limit && n <= self.byte_limit - s.bytes {
            match self.tx.try_send(job) {
                Ok(()) => {
                    s.pending += 1;
                    s.bytes += n;
                    s.accepted += 1;
                    return;
                }
                Err(mpsc::TrySendError::Full(j) | mpsc::TrySendError::Disconnected(j)) => job = j,
            }
        }
        s.fallback += 1;
        drop(s);
        persist(&self.cache, &self.stats, job);
    }

    pub fn drain(self) -> Stats {
        drop(self.tx);
        self.handle.join().unwrap();
        Arc::into_inner(self.stats).unwrap().into_inner().unwrap()
    }
}
