//! Read one successfully made raw SRV under the #68 publication guard.
use super::{HostHeap, capture};
use std::sync::atomic::Ordering;

impl HostHeap {
    pub(crate) fn slot69(&self, index: usize) -> Option<([u32; 2], u32)> {
        if self.sampler
            || self.strides.is_none()
            || self.count < capture::N as u32
            || self.dynamic_base <= self.count
            || index >= capture::N
        {
            return None;
        }
        let origin = crate::frame::current();
        let shifts = &self.shifts.as_ref()?.2;
        let held = self.made.try_lock().ok()?;
        let pending = self.changed.try_lock().ok()?;
        if self.buffer_views_frame.load(Ordering::Acquire) != origin
            || pending.contains(&(index as u32))
            || !shifts.identity.observing()
        {
            return None;
        }
        let key = *held.get(index)?;
        let stride = self.strides_held.get(index)?.load(Ordering::Relaxed);
        let shift = u32::from(shifts.held.get(index)?.load(Ordering::Acquire));
        let width = self.city_width.get(index)?.load(Ordering::Relaxed);
        if crate::frame::current() != origin
            || (key == 0 && (stride != 0 || shift != 0))
            || (key != 0 && key >> 32 == 0)
            || !shifts.identity.observing()
        {
            return None;
        }
        Some(([stride, shift], width))
    }
}
