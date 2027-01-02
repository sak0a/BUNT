//! A producer that finishes before its predecessor lets other threads run.
//!
//! The title reserves slots at title+0x2425D0 and publishes them in order at
//! +0x2426C3. A producer repeatedly tries a locked exchange, even when the
//! previous producer has lost its core. After one failure, read the counter
//! with pauses and occasionally yield until the same exchange can succeed.
//! No other queue or lock participates. A stalled producer still holds up
//! its successors.
//!
//! GimzzyLarp c1f7f95 identified this put. LarpCity 4c57e10 (queue_turn.rs)
//! located the publication loop. Both are GPL-3.0-or-later.

use super::Image;
use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
use windows_sys::Win32::System::Threading::Sleep;

pub(super) const SWITCH: &str = "BUNT_QUEUE_TURNS";

const PUT: usize = 0x24_25D0;
const PUBLISH: usize = 0x24_26C3;
// mov eax, edi; lock cmpxchg word [rsi+14h], dx; jne PUBLISH
const RETRY: [u8; 10] = [0x89, 0xF8, 0x66, 0xF0, 0x0F, 0xB1, 0x56, 0x14, 0x75, 0xF6];
const SITES: [(usize, &[u8]); 4] = [
    // push r14, rsi, rdi, rbp, rbx; sub rsp, 20h
    (
        PUT,
        &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20],
    ),
    // movzx eax, word [rsi+10h]; cmp ax, dx; jne PUBLISH; int3
    (
        PUBLISH - 10,
        &[0x0F, 0xB7, 0x46, 0x10, 0x66, 0x39, 0xD0, 0x75, 0x01, 0xCC],
    ),
    (PUBLISH, &RETRY),
    // add rsp, 20h; pop rbx, rbp, rdi, rsi, r14; ret
    (
        PUBLISH + RETRY.len(),
        &[
            0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0xC3,
        ],
    ),
];

/// The queue is in rsi, the reserved slot in di and its successor in dx.
/// A successful exchange leaves eax as the title did. Only the epilogue
/// follows, so the other volatile registers are dead. Five pushes in the
/// put align the stack before the call here. Saving rdx aligns it again.
#[unsafe(naked)]
extern "system" fn publish() {
    core::arch::naked_asm!(
        "2:",
        "mov eax, edi",
        "lock cmpxchg word ptr [rsi + 0x14], dx",
        "je 5f",
        "3:",
        "mov ecx, 64",
        "4:",
        "pause",
        "cmp word ptr [rsi + 0x14], di",
        "je 2b",
        "dec ecx",
        "jne 4b",
        "push rdx",
        "sub rsp, 0x20",
        "call {give_way}",
        "add rsp, 0x20",
        "pop rdx",
        "jmp 3b",
        "5:",
        "ret",
        give_way = sym give_way,
    )
}

#[cfg(test)]
static YIELDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "system" fn give_way() {
    // SAFETY: this thread only. A zero interval hands over the rest of the
    // current time slice without requiring a timer or another thread's wake.
    unsafe {
        let error = GetLastError();
        Sleep(0);
        SetLastError(error);
    }
    #[cfg(test)]
    YIELDED.store(true, std::sync::atomic::Ordering::Release);
}

/// # Safety
/// As for [`super::install_guards`].
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    image.reads_on(PUT, PUBLISH)?;
    let end = PUBLISH + RETRY.len();
    image.no_jump_into(PUBLISH..end, PUT..end + SITES[3].1.len())?;
    // jmp [rip+0], followed by its destination.
    let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
    stub.extend((publish as *const () as usize).to_le_bytes());
    // SAFETY: the three instructions checked above are entered only at
    // their start. The exchange and epilogue see the same inputs. No thread
    // runs the title yet.
    unsafe { crate::call_stub(image.base + PUBLISH, &RETRY, &stub) }.map_err(|why| why.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::atomic::{AtomicU16, Ordering};
    use std::time::{Duration, Instant};

    // The test supplies an already reserved slot (r8d) and successor (dx).
    const FILL: usize = PUT + 10;
    fn stand_in() -> Title {
        let title = Title::new(PUT + 0x1000, &[(PUT, 0x200)]);
        title.write(PUT, &[0x90; 0x200]);
        for (rva, bytes) in SITES {
            title.write(rva, bytes);
        }
        // mov rsi, rcx; mov edi, r8d
        title.write(FILL, &[0x48, 0x89, 0xCE, 0x44, 0x89, 0xC7]);
        title
    }

    #[test]
    fn changed_code_or_a_jump_into_the_exchange_is_left_alone() {
        let title = stand_in();
        refuses_every_changed_byte(title, &SITES, install);
        // A direct jump to the second displaced instruction.
        let mut jump = vec![0xE9];
        jump.extend(((PUBLISH + 2 - FILL - 5) as u32).to_le_bytes());
        title.write(FILL, &jump);
        // SAFETY: only the stand-in, before execution.
        assert!(
            unsafe { install(title.image()) }
                .unwrap_err()
                .contains("jumps into")
        );
        assert_eq!(title.read(PUBLISH), RETRY);
    }

    #[test]
    fn later_slot_yields_then_publishes_in_order_across_wrap() {
        let title = stand_in();
        use super::super::selected;
        assert!(!selected(|_| None).any(|g| g.switch == SWITCH));
        let guard = selected(|name| (name == SWITCH).then(|| "1".into()))
            .find(|g| g.switch == SWITCH)
            .unwrap();
        // SAFETY: only the stand-in, before execution.
        unsafe { (guard.install)(title.image()) }.unwrap();
        type Queue = [AtomicU16; 12];
        const OPEN: usize = 0x14 / 2;
        // SAFETY: the stand-in reads the queue's word at 10h and only
        // changes its counter at 14h. The test supplies both slots.
        let put: extern "system" fn(&Queue, u32, u32) -> u32 =
            unsafe { std::mem::transmute(title.base + PUT) };
        let queue: Queue = [const { AtomicU16::new(0) }; 12];
        queue[0x10 / 2].store(3, Ordering::Relaxed);
        queue[OPEN].store(5, Ordering::Relaxed);
        YIELDED.store(false, Ordering::Relaxed);
        assert_eq!(put(&queue, 6, 5), 5);
        assert_eq!(queue[OPEN].load(Ordering::Acquire), 6);
        assert!(!YIELDED.load(Ordering::Acquire));
        std::thread::scope(|scope| {
            let later = scope.spawn(|| {
                // SAFETY: the worker's own last error.
                unsafe {
                    SetLastError(1234);
                    let result = put(&queue, 1, 0);
                    (result, GetLastError())
                }
            });
            let start = Instant::now();
            while !YIELDED.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(2) {
                std::thread::yield_now();
            }
            // Release the worker even if the old loop never yielded.
            let yielded = YIELDED.load(Ordering::Acquire);
            let before = queue[OPEN].load(Ordering::Acquire);
            let earlier = put(&queue, 0, 6);
            let result = later.join().unwrap();
            assert!(yielded, "the later producer never yielded");
            assert_eq!((before, earlier, result), (6, 6, (0, 1234)));
            assert_eq!(queue[OPEN].load(Ordering::Acquire), 1);
        });
    }
}
