// Included in owner.rs. One entry, one device and one single-use submission
// per epoch. Devices and backing handles never cross the public API.
use std::sync::Arc;

pub(crate) struct Memo<R> {
    scene: Arc<Scene>,
    arena: R,
    charge: usize,
}

impl<R> Memo<R> {
    pub(crate) fn new(scene: Arc<Scene>, arena: R, charge: usize) -> Option<Self> {
        (charge >= scene.bytes()).then_some(Self {
            scene,
            arena,
            charge,
        })
    }

    /// The caller must take the previous entry *after* observing a clean
    /// fence. Release mismatches before allocating anything on the device.
    /// No hash or generation identifier substitutes for byte equality.
    pub(crate) fn consume(self, next: &Scene, left: &mut usize) -> Result<Option<R>, ()> {
        if self.scene.rows != next.rows
            || self.scene.views != next.views
            || self.scene.payload != next.payload
        {
            return Ok(None);
        }
        // Root values belong to the newly built command list. They are
        // separately bounds-checked by seal() and never part of arena bytes.
        *left = left.checked_sub(self.charge).ok_or(())?;
        Ok(Some(self.arena))
    }
}
