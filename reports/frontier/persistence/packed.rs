// Use ordinary owned file bytes instead of a Windows mapped view.
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::Path;

pub(super) struct Pack {
    data: Vec<u8>,
    len: usize,
    entries: HashMap<[u8; 32], std::ops::Range<usize>>,
}

impl Pack {
    pub(super) fn from_bytes(data: Vec<u8>) -> Option<Self> {
        let mut pack = Self {
            len: data.len(),
            data,
            entries: HashMap::new(),
        };
        pack.index()?;
        Some(pack)
    }

    fn bytes(&self) -> &[u8] {
        &self.data
    }
}

include!("pack.rs");

pub(super) fn init(path: &Path) {
    let mut file = File::create_new(path).unwrap();
    file.write_all(HEADER).unwrap();
    assert!(
        WRITER
            .set(std::sync::Mutex::new(Some(Writer {
                file,
                seen: Default::default(),
            })))
            .is_ok()
    );
}

pub(super) fn hold() -> impl Drop {
    WRITER.get().unwrap().lock().unwrap()
}

pub(super) fn fail_writes(path: &Path) {
    WRITER.get().unwrap().lock().unwrap().as_mut().unwrap().file = File::open(path).unwrap();
}

pub(super) fn disabled() -> bool {
    WRITER.get().unwrap().lock().unwrap().is_none()
}

pub(super) fn finish() {
    close_writer()
}
