//! The queue slot orders removal through host enqueue. The registry only
//! tells present which slots to visit, including any handoff in progress.

use std::sync::{Arc, Mutex};

pub(crate) type Slot<T> = Arc<Mutex<Option<T>>>;
pub(crate) type Registry<T> = Mutex<Vec<Slot<T>>>;

/// Called under the slot lock on the transition from empty to pending.
pub(crate) fn list<T>(listed: &Registry<T>, slot: &Slot<T>) {
    let mut registry = listed.lock().unwrap_or_else(|e| e.into_inner());
    debug_assert!(!registry.iter().any(|q| Arc::ptr_eq(q, slot)));
    registry.push(Arc::clone(slot));
}

/// Keep the slot until the packet reaches the host and is unlisted.
/// An empty slot must mean the prior handoff is complete. The late
/// submission path does not call back into this queue.
pub(crate) fn flush<T>(listed: &Registry<T>, slot: &Slot<T>, send: impl FnOnce(T)) {
    let mut pending = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(packet) = pending.take() {
        send(packet);
        listed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|q| !Arc::ptr_eq(q, slot));
    }
}

/// Never wait on a slot with the registry locked. A submitter holding
/// that slot can need the registry to publish a new pending packet.
pub(crate) fn flush_all<T>(listed: &Registry<T>, mut send: impl FnMut(T)) {
    let slots = listed.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for slot in slots {
        flush(listed, &slot, &mut send);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::TryLockError;

    fn publish(listed: &Registry<u32>, packet: u32) -> Slot<u32> {
        let slot = Slot::default();
        {
            let mut queue = slot.lock().unwrap();
            list(listed, &slot);
            *queue = Some(packet);
        }
        slot
    }

    #[test]
    fn present_leaves_registry_available_to_a_submit_holding_the_slot() {
        let listed = Registry::default();
        let first = publish(&listed, 10);
        let mut next = None;
        flush_all(&listed, |packet| {
            assert_eq!(packet, 10);
            // During host dispatch, only this queue must be blocked. A
            // queue added after the snapshot survives this present.
            assert!(matches!(first.try_lock(), Err(TryLockError::WouldBlock)));
            assert_eq!(
                listed.try_lock().expect("registry held during send").len(),
                1
            );
            next = Some(publish(&listed, 11));
        });
        let next = next.unwrap();
        assert_eq!(*next.lock().unwrap(), Some(11));
        assert!(Arc::ptr_eq(&listed.lock().unwrap()[0], &next));
    }

    #[test]
    fn present_skips_a_queue_released_since_the_snapshot() {
        let listed = Registry::default();
        let _first = publish(&listed, 10);
        let mut later = Some(publish(&listed, 11));
        let released = Arc::downgrade(later.as_ref().unwrap());
        let mut sent = Vec::new();
        flush_all(&listed, |p| {
            sent.push(p);
            // The second slot is still in the snapshot. Last release
            // empties it and drops the queue before present gets to it.
            let slot = later.take().unwrap();
            flush(&listed, &slot, |p| sent.push(p));
        });
        assert_eq!(sent, [10, 11]);
        assert!(released.upgrade().is_none());
        assert!(listed.lock().unwrap().is_empty());
    }

    #[test]
    fn signal_racing_present_takes_the_submission_once() {
        let listed = Registry::default();
        let slot = publish(&listed, 10);
        let log = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            let (taken, start) = std::sync::mpsc::channel();
            let (checked, finish) = std::sync::mpsc::channel();
            let (registry, sent) = (&listed, &log);
            s.spawn(move || {
                flush_all(registry, |packet| {
                    taken.send(()).unwrap();
                    finish.recv().unwrap();
                    sent.lock().unwrap().push(packet);
                });
            });
            start.recv().unwrap();
            // Pause present after removal. A signal finding the slot
            // unlocked here would see None and overtake the packet.
            let blocked = matches!(slot.try_lock(), Err(TryLockError::WouldBlock));
            checked.send(()).unwrap();
            flush(&listed, &slot, |_| panic!("sent twice"));
            log.lock().unwrap().push(20);
            assert!(blocked);
        });
        assert_eq!(*log.lock().unwrap(), [10, 20]);
        assert!(listed.lock().unwrap().is_empty());
    }

    #[test]
    fn present_can_still_find_a_signal_handoff_in_progress() {
        let listed = Registry::default();
        let slot = publish(&listed, 10);
        flush(&listed, &slot, |packet| {
            assert_eq!(packet, 10);
            let snapshot = listed.try_lock().unwrap().clone();
            assert_eq!(snapshot.len(), 1);
            assert!(matches!(
                snapshot[0].try_lock(),
                Err(TryLockError::WouldBlock)
            ));
        });
        flush_all(&listed, |_| panic!("stale submission"));
    }
}
