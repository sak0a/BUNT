use super::*;
use std::sync::Mutex;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
};

/// movss [rcx], xmm1; movss [rcx+4], xmm2; mov [rcx+8], r9d; ret, in place of the title's function.
const MOVE: [u8; 15] = [
    0xF3, 0x0F, 0x11, 0x09, 0xF3, 0x0F, 0x11, 0x51, 0x04, 0x44, 0x89, 0x49, 0x08, 0xC3, 0xCC,
];
/// Three clocks, 16 bytes each, moved by `rcx`'s caller: push rbx, push rsi, sub rsp, 38h; mov rbx,
/// rcx; mov esi, r9d; movss [rsp+20h], xmm1; movss [rsp+28h], xmm2.
const BEGIN: [u8; 23] = [
    0x53, 0x56, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x89, 0xCB, 0x44, 0x89, 0xCE, 0xF3, 0x0F, 0x11, 0x4C, 0x24, 0x20, 0xF3,
    0x0F, 0x11, 0x54, 0x24,
];
const MOVES: usize = 0x3040;
const CALLER: usize = 0x34D0;

/// The caller's code, and where its calls are: so many, for three clocks. (As in the title a clock
/// is moved at more places than one.)
fn caller(calls: u8) -> (Vec<u8>, Vec<usize>) {
    let many = calls;
    let mut code = [&BEGIN[..], &[0x28]].concat();
    let mut calls = Vec::new();
    for i in 0..many {
        // lea rcx, [rbx + 16 clock]; movss xmm1, [rsp+20h]; movss xmm2, [rsp+28h]; mov r9d, esi
        code.extend([0x48, 0x8D, 0x4B, 16 * (i % 3)]);
        code.extend([0xF3, 0x0F, 0x10, 0x4C, 0x24, 0x20, 0xF3, 0x0F, 0x10, 0x54, 0x24, 0x28, 0x41, 0x89, 0xF1]);
        let at = CALLER + code.len();
        calls.push(at);
        code.push(0xE8);
        code.extend((MOVES as i32 - (at as i32 + 5)).to_le_bytes());
    }
    // add rsp, 38h; pop rsi; pop rbx; ret
    code.extend([0x48, 0x83, 0xC4, 0x38, 0x5E, 0x5B, 0xC3]);
    (code, calls)
}

/// (What the clocks go by is the whole process's.)
static ONE: Mutex<()> = Mutex::new(());

/// A stand-in image with both functions, its places as this build of the title has them, and where
/// it calls, `calls` times.
fn image(calls: u8) -> (usize, Places, Vec<usize>) {
    let (code, calls) = caller(calls);
    // SAFETY: address space of the test's own, never given back: ours may be called from it.
    let base = unsafe {
        let base = VirtualAlloc(std::ptr::null(), 0x10000, MEM_RESERVE, PAGE_NOACCESS) as usize;
        assert_ne!(base, 0);
        assert!(!VirtualAlloc((base + 0x3000) as *const _, 0x1000, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
        std::ptr::copy_nonoverlapping(MOVE.as_ptr(), (base + MOVES) as *mut u8, MOVE.len());
        std::ptr::copy_nonoverlapping(code.as_ptr(), (base + CALLER) as *mut u8, code.len());
        base
    };
    let blake3: &'static str = Box::leak(blake3::hash(&MOVE).to_hex().to_string().into_boxed_str());
    let known = [calls[0], calls[1], calls[calls.len() - 1]];
    let (moves, caller) = (MOVES..MOVES + MOVE.len(), CALLER..CALLER + code.len());
    (base, Places { moves, blake3, caller, calls: TITLE.calls, known }, calls)
}

/// The clocks as a frame of so many seconds leaves them: the step, the scale and the last argument.
fn frame(base: usize, seconds: f32) -> [(f32, f32, u32); 3] {
    // SAFETY: the stand-in's code, which writes to the clocks.
    let moves: extern "system" fn(*mut u32, f32, f32, u32) = unsafe { std::mem::transmute(base + CALLER) };
    let mut clocks = [0u32; 12];
    moves(clocks.as_mut_ptr(), seconds, 0.5, 1);
    std::thread::sleep(std::time::Duration::from_millis(3));
    std::array::from_fn(|i| (f32::from_bits(clocks[4 * i]), f32::from_bits(clocks[4 * i + 1]), clocks[4 * i + 2]))
}

#[test]
fn all_clocks_go_by_one_even_step_and_keep_what_else_they_are_told() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (base, places, at) = image(9);
    assert_eq!(at.len(), 9);
    // SAFETY: the stand-in, whose code nobody runs meanwhile.
    assert_eq!(unsafe { calls(base, &places) }, Ok(at));
    assert_eq!(frame(base, 0.031), [(0.031, 0.5, 1); 3]);
    // SAFETY: as above.
    assert!(unsafe { install_at(Mode::On, base, &places) });
    // SAFETY: as above. (None goes to the title's function itself now.)
    assert!(unsafe { calls(base, &places) }.is_err());
    for _ in 0..10 {
        frame(base, 0.017);
    }
    // Called late: the usual step and a little more, for each clock the same.
    let late = frame(base, 0.031);
    assert!((0.017..0.019).contains(&late[0].0), "{late:?}");
    assert_eq!(late, [(late[0].0, 0.5, 1); 3]);
    // A stop is passed on.
    assert!(frame(base, 0.4)[0].0 >= 0.4);
    held(Mode::Off);
    assert_eq!(frame(base, 0.031), [(0.031, 0.5, 1); 3]);
}

#[test]
fn with_other_code_nothing_is_held() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let whole = |base: usize| {
        // SAFETY: the stand-in's page.
        unsafe { std::slice::from_raw_parts((base + 0x3000) as *const u8, 0x1000) }.to_vec()
    };
    let refuses = |base: usize, places: &Places, why: &str| {
        let before = whole(base);
        // SAFETY: as in the test above.
        assert!(!unsafe { install_at(Mode::On, base, places) }, "{why}");
        assert!(whole(base) == before, "{why}");
    };
    let at = caller(9).1;
    let changes = [("another function", MOVES + 3, 0x08), ("a call that goes elsewhere", at[4] + 1, 0)];
    for (why, at, byte) in changes {
        let (base, places, _) = image(9);
        // SAFETY: a byte of the stand-in's.
        unsafe { ((base + at) as *mut u8).write(byte) };
        refuses(base, &places, why);
    }
    for (i, why) in ["another first call", "none at the known place", "another last call"].into_iter().enumerate() {
        let (base, mut places, _) = image(9);
        places.known[i] += 1;
        refuses(base, &places, why);
    }
    for calls in [8, 10] {
        let (base, places, _) = image(calls);
        refuses(base, &places, "more or fewer calls");
    }
    // SAFETY: refused before anything is read.
    assert!(!unsafe { install("another build", 0) });
}
