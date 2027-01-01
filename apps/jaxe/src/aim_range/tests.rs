use super::*;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
    VirtualFree,
};

/// The title's own answer at so many degrees.
fn own(degrees: f32) -> f32 {
    (22.5f32.to_radians().tan() / (degrees / 2.0).to_radians().tan()).max(1.0)
}

/// What geanpn read in the title, at the degrees beside it.
#[test]
fn the_rule_is_the_titles() {
    for (degrees, read) in [
        (18.18, 2.59),
        (8.58, 5.52),
        (35.05, 1.312),
        (40.15, 1.134),
        (44.78, 1.005),
        (45.99, 1.0),
    ] {
        assert!(
            (own(degrees) - read).abs() < 0.006,
            "{degrees}: {} for {read}",
            own(degrees)
        );
    }
    assert!((own(35.0) - SHOULDER).abs() < 0.0001);
}

#[test]
fn only_the_words_it_knows_change_anything() {
    for (value, way) in [
        ("margin", Way::Margin),
        (" Less ", Way::Less),
        ("count", Way::Count),
    ] {
        assert_eq!(asked(Some(value)), Some(way));
    }
    for value in [
        None,
        Some(""),
        Some("0"),
        Some("off"),
        Some("1"),
        Some("margin,less"),
    ] {
        assert_eq!(asked(value), None, "{value:?}");
    }
}

/// An aim's whole way in and out, a sample every 16 ms: with `less` nothing changes over the shoulder, a scope has
/// its magnification but for the shoulder's part, and nowhere is there a step the title does not make.
#[test]
fn less_has_no_step_of_its_own_on_the_way_in_or_out() {
    for narrowest in [35.0f32, 30.0, 18.2, 8.6] {
        let aim = Aim(AtomicU64::new(IDLE));
        let (mut before, mut most) = ((1.0f32, 1.0f32), 0.0f32);
        // In for 240 ms, there for 480, out for 380.
        for n in 0..90u64 {
            let t = n as f32 * 16.0;
            let part = if t < 720.0 {
                (t / 240.0).min(1.0)
            } else {
                (1.0 - (t - 720.0) / 380.0).max(0.0)
            };
            let title = own(46.0 + (narrowest - 46.0) * part);
            let (is, _) = aim.look(u8::from((1.0..720.0).contains(&t)), title, n * 16_000);
            let given = stretched(Way::Less, is, title);
            assert!(
                (1.0..=title).contains(&given),
                "{narrowest} at {t}: {given} of {title}"
            );
            assert!(
                (given - before.1).abs() <= (title - before.0).abs() + 1e-5,
                "{narrowest} at {t}: {before:?} to {title}, {given}"
            );
            (before, most) = ((title, given), most.max(given));
        }
        assert!(
            (most - (own(narrowest) / SHOULDER).max(1.0)).abs() < 1e-5,
            "{narrowest}: {most}"
        );
        assert_eq!(before, (1.0, 1.0));
    }
}

#[test]
fn an_aim_lasts_until_its_zoom_is_back_and_no_other_zoom_is_one() {
    let aim = Aim(AtomicU64::new(IDLE));
    assert_eq!(
        aim.look(0, 2.0, 0),
        (false, false),
        "a zoom without an aim: the phone, a cutscene"
    );
    assert_eq!(aim.look(1, 1.0, 10), (true, true));
    assert_eq!(aim.look(1, 1.3, 20), (true, false));
    assert_eq!(aim.look(0, 1.3, 30), (true, false));
    assert_eq!(aim.look(0, 1.2, 30 + GOES_BACK_US - 1), (true, false));
    assert_eq!(
        aim.look(0, 1.2, 30 + GOES_BACK_US),
        (false, false),
        "the camera stays where it is"
    );
    assert_eq!(
        aim.look(0, 1.2, 30 + 2 * GOES_BACK_US),
        (false, false),
        "and begins no other wait"
    );
    // Again on the way back: no new wait runs on from the one before.
    assert_eq!(aim.look(1, 1.2, 1_000_000), (true, true));
    assert_eq!(aim.look(0, 1.3, 1_100_000), (true, false));
    assert_eq!(aim.look(1, 1.2, 1_200_000), (true, true));
    assert_eq!(aim.look(0, 1.3, 1_550_000), (true, false));
    assert_eq!(aim.look(0, 1.3, 1_940_000), (true, false));
    // The zoom is back; what comes then is no part of it. Nor is anything that is no number or no such byte.
    assert_eq!(aim.look(0, 1.0, 1_941_000), (false, false));
    assert_eq!(aim.look(0, 1.3, 1_942_000), (false, false));
    for (aims, own) in [(2, 1.3), (255, 1.3), (0, f32::NAN)] {
        aim.look(1, 1.3, 2_000_000);
        assert_eq!(
            aim.look(aims, own, 2_000_001),
            (false, false),
            "{aims} {own}"
        );
    }
}

#[test]
fn only_less_gives_less_and_never_less_than_without_an_aim() {
    for own in [1.0, 1.0001, 1.3137, 1.4, 5.52] {
        for way in [Way::Count, Way::Margin] {
            assert_eq!([true, false].map(|aim| stretched(way, aim, own)), [own; 2]);
        }
        assert_eq!(stretched(Way::Less, false, own), own);
        assert_eq!(stretched(Way::Less, true, own), (own / SHOULDER).max(1.0));
    }
    // What the title makes smaller stays so, and what is no number is its own affair.
    assert_eq!(stretched(Way::Less, true, 0.9), 0.9);
    assert!(stretched(Way::Less, true, f32::NAN).is_nan());
}

/// Whose image [`BASE`] is: one of the tests that place something at a time.
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's image as far as this touches it: the call in a function of its own, which ends behind it, the
/// margin's store in another, and a stand-in for the title's rule that gives [`GIVES`].
struct Image(usize);
const SIZE: usize = 0x0AC0_0000;
const GIVES: f32 = 2.0;
/// Where the margin's store puts it.
const STORED: usize = MARGIN.0 + 8 + 0x02E1_23CD;

impl Image {
    fn new() -> Image {
        // SAFETY: address space of the test's own.
        let base = unsafe { VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE, PAGE_NOACCESS) };
        assert!(!base.is_null());
        let image = Image(base as usize);
        // mov eax, GIVES ; vmovd xmm0, eax ; ret
        let bits = GIVES.to_bits().to_le_bytes();
        image.put(
            STRETCH,
            &[&[0xB8][..], &bits, &[0xC5, 0xF9, 0x6E, 0xC0, 0xC3]].concat(),
        );
        // sub rsp, 28h ; the call ; add rsp, 28h ; ret
        image.put(
            CALL.0 - 4,
            &[
                &[0x48, 0x83, 0xEC, 0x28][..],
                &CALL.1,
                &[0x48, 0x83, 0xC4, 0x28, 0xC3],
            ]
            .concat(),
        );
        image.put(MARGIN.0, &[&MARGIN.1[..], &[0xC3]].concat());
        image.put(AIMS, &[0]);
        image.put(STORED, &[0; 4]);
        image
    }

    fn put(&self, at: usize, bytes: &[u8]) {
        let to = (self.0 + at) as *mut u8;
        // SAFETY: pages of the reservation; one that is there keeps what it holds.
        unsafe {
            assert!(
                !VirtualAlloc(to.cast(), bytes.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null()
            );
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        }
    }

    fn code(&self) -> ([u8; 5], [u8; 8]) {
        // SAFETY: both were put there.
        unsafe {
            (
                ((self.0 + CALL.0) as *const [u8; 5]).read(),
                ((self.0 + MARGIN.0) as *const [u8; 8]).read(),
            )
        }
    }

    /// The title works out its distances.
    fn distances(&self, degrees: f32) -> f32 {
        // SAFETY: the function of [`Image::new`].
        let title: extern "system" fn(f32) -> f32 =
            unsafe { std::mem::transmute(self.0 + CALL.0 - 4) };
        title(degrees)
    }

    /// The title stores the margin `value`; what is there then.
    fn margin(&self, value: f32) -> f32 {
        // SAFETY: as above, and the place it stores to.
        unsafe {
            let title: extern "system" fn(f32) = std::mem::transmute(self.0 + MARGIN.0);
            title(value);
            ((self.0 + STORED) as *const f32).read_volatile()
        }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: the whole reservation.
        unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
    }
}

/// Through the title's own call, its rule and its byte. (One test: the way asked for is the process's.)
#[test]
fn the_titles_call_gets_its_answer_and_an_aim_over_it_less() {
    let _alone = alone();
    let image = Image::new();
    assert_eq!(
        (image.distances(20.0), image.margin(3.0)),
        (GIVES, 3.0),
        "the stand-in"
    );
    assert!(WAY.set(Way::Less).is_ok());
    // SAFETY: an image with that code, which nothing runs meanwhile.
    unsafe { place(image.0, Way::Less) }.unwrap();
    assert_eq!(image.distances(20.0), GIVES, "no aim");
    image.put(AIMS, &[1]);
    assert_eq!(image.distances(20.0), GIVES / SHOULDER);
    image.put(AIMS, &[0]);
    assert_eq!(
        image.distances(20.0),
        GIVES / SHOULDER,
        "its zoom is still on the way back"
    );
    std::thread::sleep(std::time::Duration::from_micros(GOES_BACK_US + 1_000));
    assert_eq!(image.distances(20.0), GIVES);
    assert_eq!(image.margin(4.0), 3.0, "the margin is not stored any more");
    assert_eq!(
        (TIMES.load(Relaxed), f32::from_bits(MOST[0].load(Relaxed))),
        (1, GIVES)
    );
}

#[test]
fn other_code_is_left_alone_whole() {
    let _alone = alone();
    for (way, at, changed) in [
        (Way::Less, MARGIN.0 + 4, true),
        (Way::Margin, CALL.0 + 2, true),
        (Way::Less, CALL.0, true),
        (Way::Count, CALL.0 + 4, true),
        // Who only counts does not touch the margin, and so does not mind it.
        (Way::Count, MARGIN.0 + 4, false),
    ] {
        let image = Image::new();
        image.put(at, &[0x90]);
        let before = (BASE.load(Relaxed), image.code());
        // SAFETY: as above.
        let placed = unsafe { place(image.0, way) };
        assert_eq!(placed.is_err(), changed, "{way:?} {at:#x}");
        if let Err(why) = placed {
            assert!(
                why.contains(&format!(
                    "title+{:#x}",
                    if at < MARGIN.0 { CALL.0 } else { MARGIN.0 }
                )),
                "{why}"
            );
            assert_eq!(
                (BASE.load(Relaxed), image.code()),
                before,
                "{way:?} {at:#x}"
            );
        } else {
            BASE.store(before.0, Relaxed);
            assert_eq!(image.code().1, before.1.1);
        }
    }
}

#[test]
fn the_call_is_of_the_titles_rule_and_the_store_where_it_is_said() {
    let to = |at: usize, len: usize, rel: [u8; 4]| {
        (at + len).wrapping_add_signed(i32::from_le_bytes(rel) as isize)
    };
    assert_eq!(to(CALL.0, 5, CALL.1[1..].try_into().unwrap()), STRETCH);
    assert_eq!(to(MARGIN.0, 8, MARGIN.1[4..].try_into().unwrap()), STORED);
    assert_eq!(STORED, 0x6C6_9808);
}
