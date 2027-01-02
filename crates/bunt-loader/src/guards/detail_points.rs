//! A vehicle's list of detail points stays as short as its reader has room
//! for.
//!
//! Every frame the title adds a point to a list of a vehicle's
//! (`title+0x314bc94`), without a look at how many there are or whether the
//! same one is there. Every half to whole second another function
//! (`title+0x3d43bd0`) copies the vehicle's distance to each point, one for
//! the picture and one for each of up to six other cameras, into 256 numbers
//! on its stack, again without a look, and empties the list. While the game
//! is paused that function rests and the first goes on. Some seconds of the
//! pause menu at a high frame rate make hundreds of points, and the copy then
//! writes over the function's saved registers and its way back: the game ends
//! as the menu closes.
//!
//! The list is looked at before a point is added. One with as many points as
//! the reader has room for in every case ([`MOST`]) is shortened first
//! ([`shorten`]): equal points become one, which leaves next to nothing of a
//! pause. If more than [`LEFT`] different ones remain, a moving vehicle's,
//! those go that lie closest between their neighbors, so that the rest still
//! spans the whole way since the list was last read. A shorter list is as the
//! title has it.
//!
//! Nobody else has the list then, by the title's own code: when the list is
//! full it copies the points to new memory at this very place, gives the old
//! memory back and stores the new address, without a lock.
//!
//! The fault and the place are from the PengVIn authors' vehicle guard, as
//! LarpCity (3d150012, `detail_points.rs`) and the title guards of the Linux
//! port (JaxeMaster, 67dc9c94, `vehicle_lod_distances.rs`) have them, all
//! GPL-3.0-or-later. Those keep the latest 34 different points.

use super::Image;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) const SWITCH: &str = "BUNT_DETAIL_POINTS_GUARD";

/// Where a point is added: `mov rdx, [rsp+40h]`, [`ROOM`], and `jne` to
/// [`STORE_AT`], else the list gets more memory.
const ADD_AT: usize = 0x314_BC8F;
const ADD: [u8; 23] = [
    0x48, 0x8B, 0x54, 0x24, 0x40, 0x8B, 0x85, 0xCC, 0x04, 0x00, 0x00, 0x3B, 0x85, 0xC8, 0x04, 0x00,
    0x00, 0x0F, 0x85, 0xB1, 0x02, 0x00, 0x00,
];
/// `mov eax, [rbp+4CCh]` (how many), `cmp eax, [rbp+4C8h]` (room for how many).
const ROOM_AT: usize = ADD_AT + 5;
const ROOM: [u8; 12] = [
    0x8B, 0x85, 0xCC, 0x04, 0x00, 0x00, 0x3B, 0x85, 0xC8, 0x04, 0x00, 0x00,
];
/// The count goes up by one, and a point's place (`xmm7`), scale (`xmm6`)
/// and mark (`cl`) are stored at `[rbp+4D0h]` + 32 * its number.
const STORE_AT: usize = 0x314_BF57;
const STORE: [u8; 45] = [
    0x48, 0x8B, 0xBD, 0xD0, 0x04, 0x00, 0x00, 0x8D, 0x48, 0x01, 0x89, 0xC0, 0x89, 0x8D, 0xCC, 0x04,
    0x00, 0x00, 0x48, 0x8B, 0x8C, 0x24, 0xC8, 0x00, 0x00, 0x00, 0x48, 0xC1, 0xE0, 0x05, 0xC5, 0xF8,
    0x29, 0x3C, 0x07, 0xC5, 0xFA, 0x11, 0x74, 0x07, 0x10, 0x88, 0x4C, 0x07, 0x14,
];
/// The reader has room for 100h numbers: `mov qword ptr [rsp+1B8h], 100h`.
const READER_AT: usize = 0x3D4_3CE7;
const READER: [u8; 12] = [
    0x48, 0xC7, 0x84, 0x24, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
];
/// It reads this list: `mov r12d, [rsi+4CCh]`.
const READ_AT: usize = 0x3D4_3E00;
const READ: [u8; 7] = [0x44, 0x8B, 0xA6, 0xCC, 0x04, 0x00, 0x00];
/// A number put behind the others, for the picture and for another camera,
/// with no look at the room.
const FIRST_AT: usize = 0x51E_CE45;
const FIRST: [u8; 18] = [
    0x41, 0x8B, 0x4E, 0x04, 0x8D, 0x41, 0x01, 0x41, 0x89, 0x46, 0x04, 0xC4, 0xC1, 0x7A, 0x11, 0x44,
    0x8E, 0x08,
];
const OTHER_AT: usize = 0x51E_CF70;
const OTHER: [u8; 16] = [
    0x41, 0x89, 0xC1, 0xFF, 0xC0, 0x41, 0x89, 0x46, 0x04, 0xC4, 0x81, 0x7A, 0x11, 0x6C, 0x8E, 0x08,
];
const SITES: [(usize, &[u8]); 6] = [
    (ADD_AT, &ADD),
    (STORE_AT, &STORE),
    (READER_AT, &READER),
    (READ_AT, &READ),
    (FIRST_AT, &FIRST),
    (OTHER_AT, &OTHER),
];

/// A point: its place (four `f32`), its scale (`f32`), a mark (`u8`), and
/// bytes that the title does not write.
type Point = [u8; 32];
const SCALE: usize = 16;
const SAID: usize = 21;
/// The reader's numbers, and how many a point takes at the most: one for the
/// picture and one for each of the title's six places for other cameras.
const NUMBERS: usize = 0x100;
const CAMERAS: usize = 7;
/// The points the reader has room for, next to the vehicle's own place.
const MOST: usize = NUMBERS / CAMERAS - 1;
/// The different points a shortened list has at the most. The gap to [`MOST`]
/// is how many frames pass until it is shortened again.
const LEFT: usize = 26;

/// The list in the vehicle's part, 4C8h into it.
#[repr(C)]
struct List {
    room: u32,
    count: u32,
    points: *mut Point,
}
const LIST: usize = 0x4C8;

/// In place of [`ROOM`], with the vehicle's part in `rbp`. The code behind it
/// goes by `eax` and the flags of the compare. `rdx` was loaded just before.
/// It and every other general register a call may change are kept, with the
/// low halves of `xmm0` to `xmm5`. The upper halves need not be: the title's
/// function uses whole vector registers in two copies only, one near its
/// start and one near its end, and comes here in between.
#[unsafe(naked)]
extern "system" fn room() {
    core::arch::naked_asm!(
        "cmp dword ptr [rbp + 0x4cc], {most}",
        "jae 2f",
        "3:",
        "mov eax, [rbp + 0x4cc]",
        "cmp eax, [rbp + 0x4c8]",
        "ret",
        "2:",
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "sub rsp, 0x88",
        "movups [rsp + 0x20], xmm0",
        "movups [rsp + 0x30], xmm1",
        "movups [rsp + 0x40], xmm2",
        "movups [rsp + 0x50], xmm3",
        "movups [rsp + 0x60], xmm4",
        "movups [rsp + 0x70], xmm5",
        "mov rcx, rbp",
        "call {full}",
        "movups xmm0, [rsp + 0x20]",
        "movups xmm1, [rsp + 0x30]",
        "movups xmm2, [rsp + 0x40]",
        "movups xmm3, [rsp + 0x50]",
        "movups xmm4, [rsp + 0x60]",
        "movups xmm5, [rsp + 0x70]",
        "add rsp, 0x88",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "jmp 3b",
        most = const MOST,
        full = sym full,
    )
}

/// A list with [`MOST`] points or more, to which one is about to be added.
extern "system" fn full(part: *mut u8) {
    // SAFETY: the title's vehicle part. The title adds to this list next, on
    // this thread, and its points up to the count are there.
    let (count, left) = unsafe {
        let list = &mut *part.add(LIST).cast::<List>();
        let count = list.count;
        if list.points.is_null() || count > list.room {
            return;
        }
        let points = std::slice::from_raw_parts_mut(list.points, count as usize);
        list.count = shorten(points) as u32;
        (count, list.count)
    };
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::info!(
            times,
            "guard: a vehicle's {count} detail points were brought down to {left} ({SWITCH})"
        );
    }
}

/// Brings at most [`LEFT`] different points to the front, in their order, and
/// gives how many they are. The oldest and the newest are among them.
fn shorten(points: &mut [Point]) -> usize {
    let mut kept = [[0; size_of::<Point>()]; MOST];
    let mut first = MOST;
    for point in points.iter().rev() {
        if first == 0 {
            break;
        }
        if !kept[first..].iter().any(|k| k[..SAID] == point[..SAID]) {
            first -= 1;
            kept[first] = *point;
        }
    }
    kept.copy_within(first.., 0);
    let mut n = MOST - first;
    while n > LEFT {
        let gap = |&at: &usize| apart(&kept[at - 1], &kept[at], &kept[at + 1]);
        let least = (1..n - 1).min_by(|a, b| gap(a).total_cmp(&gap(b)));
        let gone = least.unwrap_or(0);
        kept.copy_within(gone + 1..n, gone);
        n -= 1;
    }
    points[..n].copy_from_slice(&kept[..n]);
    n
}

/// How far the points before and behind `point` are apart, squared. A point
/// whose scale and mark neither of them has is not between them.
fn apart(before: &Point, point: &Point, behind: &Point) -> f32 {
    let what = |p: &Point| <[u8; SAID - SCALE]>::try_from(&p[SCALE..SAID]).expect("five bytes");
    if what(before) != what(point) && what(behind) != what(point) {
        return f32::INFINITY;
    }
    let axis = |p: &Point, n: usize| {
        f32::from_le_bytes(p[4 * n..4 * n + 4].try_into().expect("four bytes"))
    };
    (0..3)
        .map(|n| (axis(behind, n) - axis(before, n)).powi(2))
        .sum()
}

/// Has the title of `image` look at a list before it adds to it.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    // jmp [rip+0]; the address
    let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
    stub.extend((room as *const () as usize).to_le_bytes());
    // SAFETY: two whole instructions, compared. The one jump of the function
    // near them goes in front of them. `room` does what they do and keeps the
    // rest. No thread runs them yet.
    unsafe { crate::call_stub(image.base + ROOM_AT, &ROOM, &stub) }
        .map_err(|e| format!("title+{ROOM_AT:#x}: {e}"))
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;

    #[repr(C, align(32))]
    #[derive(Clone, Copy)]
    struct Aligned(Point);

    fn point(at: [f32; 3], scale: f32, mark: u8, rest: u8) -> Point {
        let mut point = [rest; 32];
        let floats = [at[0], at[1], at[2], 1.0, scale];
        for (n, float) in floats.iter().enumerate() {
            point[4 * n..4 * n + 4].copy_from_slice(&float.to_le_bytes());
        }
        point[20] = mark;
        point
    }

    fn x(point: &Point) -> f32 {
        f32::from_le_bytes(point[..4].try_into().unwrap())
    }

    #[test]
    fn a_full_list_and_the_vehicle_fit_the_reader_with_every_camera() {
        const { assert!((1 + MOST) * CAMERAS <= NUMBERS && (2 + MOST) * CAMERAS > NUMBERS) };
        const { assert!(LEFT < MOST) };
        assert_eq!(ADD[5..17], ROOM);
        let to = i32::from_le_bytes(ADD[19..].try_into().unwrap());
        assert_eq!(
            (ADD_AT + ADD.len()).wrapping_add_signed(to as isize),
            STORE_AT
        );
        let numbers = u32::from_le_bytes(READER[8..].try_into().unwrap());
        assert_eq!(numbers as usize, NUMBERS);
        let offset = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().unwrap()) as usize;
        assert_eq!(
            offset(&ROOM[2..6]),
            LIST + std::mem::offset_of!(List, count)
        );
        assert_eq!(offset(&ROOM[8..]), LIST + std::mem::offset_of!(List, room));
        assert_eq!(
            offset(&STORE[3..7]),
            LIST + std::mem::offset_of!(List, points)
        );
        assert_eq!(offset(&READ[3..]), LIST + std::mem::offset_of!(List, count));
    }

    #[test]
    fn equal_points_become_one_and_nothing_different_is_lost_of_a_pause() {
        // One place in every frame, with other bytes behind it.
        let mut pause: Vec<_> = (0..MOST)
            .map(|n| point([4.0; 3], 1.0, 1, n as u8))
            .collect();
        assert_eq!(shorten(&mut pause), 1);
        assert_eq!(pause[0], point([4.0; 3], 1.0, 1, MOST as u8 - 1));
        // Three in turn, one with another mark only and one with another scale.
        let three = [
            point([1.0; 3], 1.0, 0, 0),
            point([1.0; 3], 1.0, 1, 0),
            point([1.0; 3], 2.0, 0, 0),
        ];
        let mut turns: Vec<_> = (0..MOST).map(|n| three[n % 3]).collect();
        assert_eq!(shorten(&mut turns), 3);
        for one in three {
            assert!(turns[..3].contains(&one));
        }
        assert_eq!(shorten(&mut []), 0);
    }

    #[test]
    fn a_point_of_another_kind_is_not_taken_for_one_on_the_way() {
        let mut points: Vec<_> = (0..MOST)
            .map(|n| point([n as f32, 0.0, 0.0], 1.0, u8::from(n == 17), 0))
            .collect();
        let odd = points[17];
        assert_eq!(shorten(&mut points), LEFT);
        assert!(points[..LEFT].contains(&odd));
        // Places that are no numbers do not stop it.
        let mut points: Vec<_> = (0..MOST)
            .map(|n| point([f32::NAN, n as f32, 0.0], 1.0, 0, 0))
            .collect();
        assert_eq!(shorten(&mut points), LEFT);
    }

    /// A car passes the camera at 40 m/s, 5 m away and early in the second
    /// the reader rests, at 240 frames a second: the distance the reader
    /// finds must be the one it finds in the title's whole list.
    #[test]
    fn a_shortened_list_still_has_the_closest_point_of_the_way() {
        let whole: Vec<_> = (0..240)
            .map(|n| point([-6.0 + n as f32 / 6.0, 5.0, 0.0], 1.0, 0, 0))
            .collect();
        let closest = |points: &[Point]| {
            points
                .iter()
                .map(|p| x(p).hypot(5.0))
                .fold(f32::INFINITY, f32::min)
        };
        let mut list: Vec<Point> = Vec::new();
        for one in &whole {
            if list.len() >= MOST {
                let left = shorten(&mut list);
                list.truncate(left);
            }
            list.push(*one);
            assert!(list.len() <= MOST);
        }
        assert_eq!((list[0], list.last()), (whole[0], whole.last()));
        assert!(
            list.windows(2).all(|two| x(&two[0]) < x(&two[1])),
            "in order"
        );
        let widest = list
            .windows(2)
            .map(|two| x(&two[1]) - x(&two[0]))
            .fold(0.0, f32::max);
        assert!(widest < 4.0, "{widest} m between two points");
        let (all, ours) = (closest(&whole), closest(&list));
        assert!((ours - all).abs() < 0.4, "{ours} m, of all points {all} m");
        // The latest points alone, as many as fit, are far from it.
        let latest = closest(&whole[whole.len() - MOST..]);
        assert!(latest - all > 20.0, "{latest} m");
    }

    /// The title's code from [`ADD_AT`] on with its own store, as `fn(part,
    /// point, value) -> value + 1111h`, or 0 where it gives the list more
    /// memory. `value` goes through `rdx`, 1111h through `r8` to `r11`.
    fn stand_in() -> Title {
        let title = Title::new(
            0x51E_E000,
            &[(0x314_B000, 0x1000), (READER_AT, 0x200), (FIRST_AT, 0x200)],
        );
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        // push rbp; push rdi; sub rsp, 0F8h; [rsp+0D0h] = xmm6;
        // [rsp+0E0h] = xmm7; rbp = rcx; xmm7 = [rdx]; xmm6 = [rdx+10h];
        // ecx = byte [rdx+14h]; [rsp+0C8h] = rcx; [rsp+40h] = r8; r8d = 1;
        // r9d = 10h; r10d = 100h; r11d = 1000h
        const ENTER: [u8; 77] = [
            0x55, 0x57, 0x48, 0x81, 0xEC, 0xF8, 0x00, 0x00, 0x00, 0x0F, 0x11, 0xB4, 0x24, 0xD0,
            0x00, 0x00, 0x00, 0x0F, 0x11, 0xBC, 0x24, 0xE0, 0x00, 0x00, 0x00, 0x48, 0x89, 0xCD,
            0x0F, 0x10, 0x3A, 0xF3, 0x0F, 0x10, 0x72, 0x10, 0x0F, 0xB6, 0x4A, 0x14, 0x48, 0x89,
            0x8C, 0x24, 0xC8, 0x00, 0x00, 0x00, 0x4C, 0x89, 0x44, 0x24, 0x40, 0x41, 0xB8, 0x01,
            0x00, 0x00, 0x00, 0x41, 0xB9, 0x10, 0x00, 0x00, 0x00, 0x41, 0xBA, 0x00, 0x01, 0x00,
            0x00, 0x41, 0xBB, 0x00, 0x10, 0x00, 0x00,
        ];
        // rax = rdx + r8 + r9 + r10 + r11
        const SUM: [u8; 13] = [
            0x4A, 0x8D, 0x04, 0x02, 0x4C, 0x01, 0xC8, 0x4C, 0x01, 0xD0, 0x4C, 0x01, 0xD8,
        ];
        // xmm6 = [rsp+0D0h]; xmm7 = [rsp+0E0h]; add rsp, 0F8h; pop rdi;
        // pop rbp; ret
        const LEAVE: [u8; 26] = [
            0x0F, 0x10, 0xB4, 0x24, 0xD0, 0x00, 0x00, 0x00, 0x0F, 0x10, 0xBC, 0x24, 0xE0, 0x00,
            0x00, 0x00, 0x48, 0x81, 0xC4, 0xF8, 0x00, 0x00, 0x00, 0x5F, 0x5D, 0xC3,
        ];
        title.write(ADD_AT - ENTER.len(), &ENTER);
        // xor eax, eax
        title.write(ADD_AT + ADD.len(), &[0x31, 0xC0]);
        title.write(ADD_AT + ADD.len() + 2, &LEAVE);
        title.write(STORE_AT + STORE.len(), &SUM);
        title.write(STORE_AT + STORE.len() + SUM.len(), &LEAVE);
        title
    }

    /// The most numbers the reader writes in a pause of 1,000 frames after a
    /// vehicle came to a stand, with every camera in use.
    fn longest_list(title: Title) -> usize {
        // SAFETY: the function written by `stand_in`.
        let add: extern "system" fn(*mut u8, *const Point, u64) -> u64 =
            unsafe { std::mem::transmute(title.base + ADD_AT - 77) };
        let mut points = vec![Aligned([0; 32]); 1_000];
        let mut part = vec![0u64; 0x500 / 8];
        let part = part.as_mut_ptr().cast::<u8>();
        // SAFETY: inside `part`.
        let list = unsafe { &raw mut *part.add(LIST).cast::<List>() };
        let set = |room, count| {
            let points = points.as_ptr().cast_mut().cast();
            // SAFETY: as above; no reference to the list is alive.
            unsafe {
                list.write(List {
                    room,
                    count,
                    points,
                })
            };
        };
        // SAFETY: as above.
        let count = || unsafe { (&raw const (*list).count).read() } as usize;
        set(1_000, 0);
        let mut most = 0;
        for n in 0..1_000 {
            let new = point([n.min(60) as f32, 0.0, 0.0], 1.5, 7, 0);
            assert_eq!(add(part, &new, 0x5_0000), 0x5_1111, "{n}");
            // SAFETY: the point the title has just stored.
            let stored = unsafe { (*list).points.add(count() - 1).read() };
            assert_eq!(stored[..SAID], new[..SAID], "the title's own store");
            most = most.max(count());
        }
        // A list with no room left gets more memory, as before.
        set(4, 4);
        assert_eq!(add(part, &points[0].0, 0), 0);
        assert_eq!(count(), 4);
        points.clear();
        (1 + most) * CAMERAS
    }

    #[test]
    fn a_long_pause_leaves_no_more_than_the_reader_has_room_for() {
        if !std::arch::is_x86_feature_detected!("avx") {
            return;
        }
        let title = stand_in();
        assert!(longest_list(title) > NUMBERS, "the title as it is");
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        assert!(longest_list(title) <= NUMBERS);
    }

    #[test]
    fn one_changed_byte_leaves_the_list_to_the_title() {
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
