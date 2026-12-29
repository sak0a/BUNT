//! The area near the camera in which the title keeps objects in full detail, held still while the camera is
//! (`near-detail` of `JAXE_PICTURE_FIXES`, build 1.0.2.1 only).
//!
//! The title makes that area from the four far corners of its view, 10,000 units away or so. A corner is a
//! point of the screen taken back through the view's three matrices (camera, lens, picture): multiplied
//! together, inverted and applied, all in single precision (+0x55ca220). The depths of the near and the far
//! end of a ray differ by five millionths of the whole, about what single precision has left once the camera
//! lies thousands of units from the origin. So a corner jumps by hundreds of units from one frame to the next
//! as the sub-pixel jitter alone changes, the sides of the area swing with it, and a small thing by the
//! player (a flower, a bottle) that a side sweeps over is gone for a frame.
//!
//! The eight calls that ask for these corners come here. The title's function runs first, for the near point
//! and for a view that has no inverse; then the far point is worked out from the same three matrices and the
//! same point in double precision. Where the title's figure was right this one is the same. The function's
//! other callers keep it, and no matrix and no distance changes.
//!
//! Cause, places and way: Clancy 64209480 (GPL-3.0-or-later).
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::detour::{self, DetourError};

/// `(view, x, y, near, far)`, a leaf function: where it is, its length and the FNV-1a hash of its code.
const CORNER: (usize, usize, u64) = (0x55c_a220, 964, 0x50f0_f85c_1e64_7a6c);
/// The calls for the area: four of a view with a lens, then four of one without.
const CALLS: [usize; 8] = [
    0xa1_c6c9, 0xa1_c6e6, 0xa1_c703, 0xa1_c720, 0xa1_c8ab, 0xa1_c8cd, 0xa1_c8ef, 0xa1_c914,
];
/// In a view, matrices of 16 floats for points written as rows: the world as the camera has it, the lens,
/// and the picture's place in pixels.
const MATRICES: [usize; 3] = [0x40, 0x80, 0x200];

/// The title's function: a point of the picture in pixels, and where it lies in the world on the view's near
/// and far planes (each with a fourth part of 1).
type Corner = unsafe extern "system" fn(*const u8, f32, f32, *mut [f32; 4], *mut [f32; 4]);
type Matrix = [[f64; 4]; 4];

static TITLE: AtomicUsize = AtomicUsize::new(0);
/// Corners asked for, and the most the title's far point was off along an axis (a float's bits, which order
/// as the numbers do where none is negative).
static ASKED: AtomicU32 = AtomicU32::new(0);
static OFF: AtomicU32 = AtomicU32::new(0);
/// The log says how far off once, after a minute or two of play.
const SAY_AT: u32 = 30_000;

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}

fn determinant(m: &Matrix) -> f64 {
    // Pairs of columns of the upper two rows with those of the lower two.
    let pair = |r: usize, a: usize, b: usize| m[r][a] * m[r + 1][b] - m[r][b] * m[r + 1][a];
    pair(0, 0, 1) * pair(2, 2, 3) - pair(0, 0, 2) * pair(2, 1, 3) + pair(0, 0, 3) * pair(2, 1, 2)
        + pair(0, 1, 2) * pair(2, 0, 3)
        - pair(0, 1, 3) * pair(2, 0, 2)
        + pair(0, 2, 3) * pair(2, 0, 1)
}

/// The point of the world that `to_picture` takes to the point (`x`, `y`) of the far plane, by Cramer's rule: each
/// part is the determinant with its row replaced, over one the four share, which the fourth divides out.
fn far_point(to_picture: &Matrix, x: f64, y: f64) -> Option<[f32; 4]> {
    let [px, py, pz, pw] = std::array::from_fn(|row| {
        let mut replaced = *to_picture;
        replaced[row] = [x, y, 1.0, 1.0];
        determinant(&replaced)
    });
    let point = [px / pw, py / pw, pz / pw].map(|v| v as f32);
    point.iter().all(|v| v.is_finite()).then_some([point[0], point[1], point[2], 1.0])
}

/// # Safety
/// `view` holds the title's matrices at [`MATRICES`].
unsafe fn to_picture(view: *const u8) -> Matrix {
    let [camera, lens, picture] = MATRICES.map(|at| {
        // SAFETY: this function's contract.
        unsafe { view.add(at).cast::<[[f32; 4]; 4]>().read_unaligned() }.map(|row| row.map(f64::from))
    });
    product(&product(&camera, &lens), &picture)
}

/// In place of the title's function at [`CALLS`].
unsafe extern "system" fn corner(view: *const u8, x: f32, y: f32, near: *mut [f32; 4], far: *mut [f32; 4]) {
    // SAFETY: stored before a call is changed; the title's function, with what it was called with.
    unsafe { std::mem::transmute::<usize, Corner>(TITLE.load(Ordering::Acquire))(view, x, y, near, far) };
    // SAFETY: the view the function has just read, and the point it has just written.
    unsafe {
        let Some(point) = far_point(&to_picture(view), f64::from(x), f64::from(y)) else { return };
        let title = far.read_unaligned();
        far.write_unaligned(point);
        let off = (0..3).map(|i| (title[i] - point[i]).abs()).fold(0.0, f32::max);
        if off.is_finite() {
            OFF.fetch_max(off.to_bits(), Ordering::Relaxed);
        }
    }
    if ASKED.fetch_add(1, Ordering::Relaxed) + 1 == SAY_AT {
        let off = f32::from_bits(OFF.load(Ordering::Relaxed));
        tracing::info!("picture: near-detail: over {SAY_AT} far corners the title's were up to {off:.0} units off");
    }
}

/// The call at `at` of the function above.
fn call_of(at: usize) -> [u8; 5] {
    let mut code = [0xe8; 5];
    code[1..].copy_from_slice(&((CORNER.0 as i64 - (at as i64 + 5)) as i32).to_le_bytes());
    code
}

/// Changes the eight calls in the retail image of `size` bytes at `base`, or none if any of the code is other
/// code.
///
/// # Safety
/// `[base, base + size)` is the mapped title image, and no title thread runs yet.
pub(crate) unsafe fn place(base: usize, size: usize) -> Result<(), DetourError> {
    let code = |at: usize, len: usize| {
        // SAFETY: inside the mapped image, asked first.
        (at + len <= size).then(|| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) })
    };
    let fnv = |bytes: &[u8]| {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
    };
    if code(CORNER.0, CORNER.1).is_none_or(|c| fnv(c) != CORNER.2) {
        return Err(DetourError::OtherCode(base + CORNER.0));
    }
    if let Some(at) = CALLS.into_iter().find(|&at| code(at, 5).is_none_or(|c| c != call_of(at))) {
        return Err(DetourError::OtherCode(base + at));
    }
    TITLE.store(base + CORNER.0, Ordering::Release);
    for at in CALLS {
        // SAFETY: a direct call of the title's, compared above; `corner` has the called function's signature.
        unsafe { detour::call_site(base + at, &call_of(at), corner as *const () as usize) }?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f64; 2] = [2560.0, 1440.0];
    const CORNERS: [[f64; 2]; 4] = [[0.0, 0.0], [SIZE[0], 0.0], SIZE, [0.0, SIZE[1]]];
    const NEAR: f64 = 0.05;
    const FAR: f64 = 10_000.0;
    /// Tangents of half the angles of view, across and up.
    const HALF: [f64; 2] = [0.8, 0.45];
    /// A place in the city, thousands of units from the origin.
    const EYE: [f64; 3] = [-3805.5, -6096.5, 12.5];
    /// The jitters of a camera that stands still, in pixels.
    const JITTERS: [[f64; 2]; 6] =
        [[0.0, 0.0], [0.25, -0.17], [-0.375, 0.28], [0.125, 0.39], [-0.44, -0.06], [0.31, 0.11]];

    /// A view of the title's, matrices in single precision among other bytes: the camera at [`EYE`], turned by
    /// `turn` about the vertical, its picture moved by `jitter`.
    fn view(turn: f64, jitter: [f64; 2]) -> [u8; 0x240] {
        let (sin, cos) = turn.sin_cos();
        let axes = [[cos, sin, 0.0], [0.0, 0.0, 1.0], [sin, -cos, 0.0]]; // right, up, back
        let mut camera = [[0.0; 4]; 4];
        for (c, axis) in axes.iter().enumerate() {
            for r in 0..3 {
                camera[r][c] = axis[r];
                camera[3][c] -= axis[r] * EYE[r];
            }
        }
        camera[3][3] = 1.0;
        let deep = FAR / (NEAR - FAR);
        let lens = [
            [1.0 / HALF[0], 0.0, 0.0, 0.0],
            [0.0, 1.0 / HALF[1], 0.0, 0.0],
            [2.0 * jitter[0] / SIZE[0], 2.0 * jitter[1] / SIZE[1], deep, -1.0],
            [0.0, 0.0, deep * NEAR, 0.0],
        ];
        let [w, h] = SIZE.map(|v| v / 2.0);
        let picture = [[w, 0.0, 0.0, 0.0], [0.0, -h, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [w, h, 0.0, 1.0]];
        let mut bytes = [0xa5; 0x240];
        for (at, m) in MATRICES.into_iter().zip([camera, lens, picture]) {
            for (i, v) in m.iter().flatten().enumerate() {
                bytes[at + 4 * i..][..4].copy_from_slice(&(*v as f32).to_le_bytes());
            }
        }
        bytes
    }

    fn ours(view: &[u8; 0x240], [x, y]: [f64; 2]) -> [f32; 4] {
        // SAFETY: a view with every matrix in it.
        far_point(&unsafe { to_picture(view.as_ptr()) }, x, y).expect("a view with an inverse")
    }

    /// The same corner with every step in single precision, as the title makes it.
    fn single(view: &[u8; 0x240], [x, y]: [f64; 2]) -> [f32; 4] {
        type M = [[f32; 4]; 4];
        // SAFETY: as above.
        let [camera, lens, picture]: [M; 3] = MATRICES.map(|at| unsafe { view.as_ptr().add(at).cast::<M>().read_unaligned() });
        let product = |a: &M, b: &M| -> M {
            std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
        };
        let m = product(&product(&camera, &lens), &picture);
        // The inverse up to its scale, by cofactors.
        let minor = |r: usize, c: usize| {
            let pick = |skip: usize| (0..4).filter(move |&i| i != skip).collect::<Vec<_>>();
            let (rows, cols) = (pick(r), pick(c));
            let at = |i: usize, j: usize| m[rows[i]][cols[j]];
            let d = at(0, 0) * (at(1, 1) * at(2, 2) - at(1, 2) * at(2, 1))
                - at(0, 1) * (at(1, 0) * at(2, 2) - at(1, 2) * at(2, 0))
                + at(0, 2) * (at(1, 0) * at(2, 1) - at(1, 1) * at(2, 0));
            if (r + c) % 2 == 0 { d } else { -d }
        };
        let point = [x as f32, y as f32, 1.0, 1.0];
        let [a, b, c, d]: [f32; 4] =
            std::array::from_fn(|out| (0..4).map(|k| point[k] * minor(out, k)).sum::<f32>());
        [a / d, b / d, c / d, 1.0]
    }

    /// How far the corners of a camera that stands still move from frame to frame, along an axis.
    fn swing(corner: fn(&[u8; 0x240], [f64; 2]) -> [f32; 4]) -> f32 {
        let mut most = 0.0f32;
        for turn in [0.3, 1.9, 4.4] {
            for at in CORNERS {
                let seen = JITTERS.map(|jitter| corner(&view(turn, jitter), at));
                for axis in 0..3 {
                    let along = || seen.iter().map(|p| p[axis]);
                    most = most.max(along().fold(f32::MIN, f32::max) - along().fold(f32::MAX, f32::min));
                }
            }
        }
        most
    }

    #[test]
    fn a_still_cameras_far_corners_hold_still() {
        // Half a pixel at the far plane, twice, is 6 units; the rest is what the title keeps in single
        // precision.
        let (single, ours) = (swing(single), swing(ours));
        assert!(ours < 10.0, "{ours} units");
        assert!(single > 100.0, "single precision: {single} units");
    }

    #[test]
    fn the_far_corners_are_where_the_lens_puts_them() {
        for turn in [0.0_f64, 0.7, 2.5, -1.3] {
            let (sin, cos) = turn.sin_cos();
            let there = view(turn, [0.0, 0.0]);
            let lens = |row: usize, column: usize| {
                let at = MATRICES[1] + 4 * (4 * row + column);
                f64::from(f32::from_le_bytes(there[at..at + 4].try_into().unwrap()))
            };
            // The far plane of the lens as the title keeps it, rounded, some way from the one asked for.
            let far = lens(3, 2) / (lens(2, 2) + 1.0);
            assert!((far / FAR - 1.0).abs() < 0.02, "{far}");
            for at in CORNERS {
                let right = (2.0 * at[0] / SIZE[0] - 1.0) * HALF[0] * far;
                let up = (1.0 - 2.0 * at[1] / SIZE[1]) * HALF[1] * far;
                let want = [EYE[0] + right * cos - far * sin, EYE[1] + right * sin + far * cos, EYE[2] + up];
                let seen = ours(&there, at);
                assert!((0..3).all(|i| (f64::from(seen[i]) - want[i]).abs() < 0.1), "{turn} {at:?}: {seen:?}, not {want:?}");
            }
        }
    }

    #[test]
    fn a_view_without_an_inverse_keeps_the_titles_corner() {
        let mut flat = view(0.3, [0.0, 0.0]);
        flat[MATRICES[1]..MATRICES[1] + 64].fill(0);
        // SAFETY: a view with every matrix in it.
        assert_eq!(far_point(&unsafe { to_picture(flat.as_ptr()) }, 0.0, 0.0), None);
    }

    /// A stand-in for the title's function: marks both points.
    unsafe extern "system" fn title(_: *const u8, x: f32, y: f32, near: *mut [f32; 4], far: *mut [f32; 4]) {
        // SAFETY: the two points of the test.
        unsafe {
            near.write([x, y, 7.0, 1.0]);
            far.write([1e6; 4]);
        }
    }

    #[test]
    fn the_hook_changes_the_far_point_alone() {
        TITLE.store(title as *const () as usize, Ordering::Release);
        let there = view(0.7, JITTERS[1]);
        let ([mut near, mut far], [x, y]) = ([[0.0f32; 4]; 2], CORNERS[2]);
        // SAFETY: a view with every matrix in it, and two points to write.
        unsafe { corner(there.as_ptr(), x as f32, y as f32, &mut near, &mut far) };
        assert_eq!((near, far), ([x as f32, y as f32, 7.0, 1.0], ours(&there, [x, y])));
    }

    #[test]
    fn a_call_names_the_function() {
        for at in CALLS {
            let to = i32::from_le_bytes(call_of(at)[1..].try_into().unwrap());
            assert_eq!((at + 5).wrapping_add_signed(to as isize), CORNER.0);
        }
    }
}
