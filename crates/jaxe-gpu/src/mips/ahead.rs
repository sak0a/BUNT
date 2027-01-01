//! The texture a drop goes to, made before the submission needs it: `JAXE_DROPS_AHEAD=1`.
//!
//! Where the title takes levels away from a texture it streams, the handle gets a smaller texture
//! and the card copies the levels that stay. Nothing is read for that, so the texture was made by the
//! drain that sends the copies: on the submitting thread, with the submission lock held and the
//! frame behind it, a call into the graphics kernel for each. (A growth's is made as its read lands,
//! on a thread of the storage's.) In 13 of the 15 long frames of a lap that the submitting thread held,
//! the sending of textures took 56 ms more than usual and textures made 93, on all threads (RX 9070 XT,
//! native 1440p). That these are drops is read in the code, not counted.
//!
//! With the switch a thread of ours makes it, and the change is complete once it is there, as one
//! with reads is once they have landed. Until then the handle shows what it showed. So no drain
//! meets a texture that is not made, and none waits for one. A handle's changes still come one after
//! the other, and the title's own questions have the answers they had: no read is pending.
//!
//! Clancy and Coroq make these ahead too, both as the copies are queued, where a submission can
//! overtake them (`clancy-mips-ahead`, `COROQ_TEXTURES_AHEAD`; GPL-3.0-or-later). The idea is theirs.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};

use super::{Change, advance, record_in, with_mips};
use crate::texevents::{Hosted, Maker};

/// The handle, the change's number in it, and the texture.
type Asked = (u64, u64, Arc<Hosted>);

fn on(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim(), "1" | "on" | "true" | "yes"))
}

fn maker() -> Option<&'static Sender<Asked>> {
    static MAKER: OnceLock<Option<Sender<Asked>>> = OnceLock::new();
    MAKER
        .get_or_init(|| {
            if !on(std::env::var("JAXE_DROPS_AHEAD").ok().as_deref()) {
                return None;
            }
            let (ask, asked) = channel();
            match std::thread::Builder::new().name("jaxe-drops".into()).spawn(move || run(asked)) {
                Ok(_) => tracing::info!("mip handles: the texture of a drop is made on a thread of its own (JAXE_DROPS_AHEAD)"),
                Err(error) => {
                    tracing::warn!(%error, "mip handles: no thread for the textures of drops, the submissions make them");
                    return None;
                }
            }
            Some(ask)
        })
        .as_ref()
}

/// Has the texture of the change `c` of `handle` made there if no read will make it: `c` waits for it
/// then. Called with the handles' lock held, which the thread takes to say that it is done.
pub(super) fn ask(handle: u64, c: &mut Change) {
    let drops = c.new.0 == c.new.1 && !c.found;
    let Some(hosted) = c.hosted.as_ref().filter(|hosted| drops && hosted.made().is_none()) else { return };
    c.making = maker().is_some_and(|ask| ask.send((handle, c.id, hosted.clone())).is_ok());
}

/// How many were made, for the log.
static MADE: AtomicU64 = AtomicU64::new(0);

/// Those made since the last call.
pub(super) fn made() -> u64 {
    MADE.swap(0, Relaxed)
}

fn run(asked: Receiver<Asked>) {
    crate::host::frame_thread();
    for (handle, change, hosted) in asked {
        #[cfg(test)]
        drop(tests::HOLD.lock());
        // (Refused, it is none for the drain either, as before.)
        hosted.texture(Maker::Thread);
        MADE.fetch_add(1, Relaxed);
        with_mips(|m| {
            // (Released meanwhile: nobody waits.)
            let Ok(r) = record_in(&mut m.slots, handle) else { return };
            let Some(c) = r.changes.iter_mut().find(|c| c.id == change) else { return };
            c.making = false;
            advance(&mut m.store, handle, r);
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Mutex;

    /// The thread makes nothing while this is held.
    pub(crate) static HOLD: Mutex<()> = Mutex::new(());

    #[test]
    fn it_is_off_unless_asked() {
        assert!([None, Some(""), Some("0"), Some("off"), Some("no")].iter().all(|v| !super::on(*v)));
        assert!([Some("1"), Some(" on ")].iter().all(|v| super::on(*v)));
    }
}
