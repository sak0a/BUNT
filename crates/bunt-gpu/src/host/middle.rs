//! A picture of 16:9 on a screen of another shape (1920x1200, 3440x1440).
//!
//! Windows stretches the swap chain's buffers over the window. Buffers of the picture's shape come out distorted on
//! such a screen, so the picture was drawn into them squeezed, for the stretch to put it right
//! ([`crate::planes::aspect_viewport`]). That scaled it twice, and left 972 of 1080 rows on 1920x1200 and 1905 of 2560
//! columns on 3440x1440.
//!
//! Where the window covers its screen the buffers now have the window's size, which Windows shows as they are. The
//! picture has the largest place of its shape in the middle, in whole pixels, with black beside it: one of just that
//! size is shown pixel for pixel, any other is scaled once.
//!
//! All else is as before: a window that does not cover its screen (with `BUNT_BORDERLESS_SHORT=1` it is a row short, so
//! that Windows goes on composing it), buffers that are not kept to the screen's size (`BUNT_PRESENT_CAP`), a picture
//! to be stretched (`BUNT_STRETCH=1`), one that is not 16:9 (the ultrawide output), and a swap chain that makes frames
//! of its own out of the buffers (XeSS, `BUNT_FSR_FG_SWAPCHAIN=1`). `BUNT_PRESENT_MIDDLE=0` turns it off.

use std::sync::atomic::AtomicBool;

use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Place {
    buffers: [u32; 2],
    /// Left, top, width and height in them.
    picture: [u32; 4],
}

static PLACE: Mutex<Option<Place>> = Mutex::new(None);
static IN_WINDOW: Mutex<Option<[f32; 4]>> = Mutex::new(None);
/// The buffers could not be made in the window's size: not asked for again.
static REFUSED: AtomicBool = AtomicBool::new(false);

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("BUNT_PRESENT_MIDDLE").is_ok_and(|v| matches!(v.trim(), "0" | "off"));
        tracing::info!(on, "present: on a screen that is not 16:9 the picture in the middle, scaled once at most (BUNT_PRESENT_MIDDLE)");
        on
    }) && !REFUSED.load(Ordering::Relaxed)
}

fn is_16_9([w, h]: [u32; 2]) -> bool {
    let [w, h] = [w, h].map(u64::from);
    (w * 9).abs_diff(h * 16) * 100 < h * 16
}

/// The place of a picture of `size` in a window of `client`, if that covers a `screen` of another shape.
fn middle(size: [u32; 2], client: [u32; 2], screen: [u32; 2]) -> Option<[u32; 4]> {
    let [pw, ph, w, h] = [size[0], size[1], client[0], client[1]].map(u64::from);
    if client != screen || !is_16_9(size) || crate::planes::aspect_viewport_for(size, client).is_none() {
        return None;
    }
    let of = |side: u64, part: u64, whole: u64| (side * part + whole / 2) / whole;
    let [fw, fh] = if pw * h > ph * w { [w, of(w, ph, pw)] } else { [of(h, pw, ph), h] };
    Some([(w - fw) / 2, (h - fh) / 2, fw, fh].map(|n| n as u32))
}

/// The size of the swap chain's buffers for a picture that comes to `size` on the screen ([`present_cap`]), and with it
/// its place in them from here on ([`at`]), and in the window ([`picture_in_window`]). `plain`: it is Windows' own
/// swap chain.
pub(super) fn buffers(size: [u32; 2], plain: bool) -> [u32; 2] {
    let mut place = PLACE.lock().unwrap_or_else(|e| e.into_inner());
    let new = if plain && caps() && !crate::planes::stretches() && on() {
        match window_sample::client_and_screen() {
            Some([client, screen]) => middle(size, client, screen).map(|picture| Place { buffers: client, picture }),
            // Nothing of it shows: it stays as it is until it does.
            None => *place,
        }
    } else {
        None
    };
    if *place != new {
        if let Some(Place { buffers, picture }) = new {
            tracing::info!(?buffers, ?picture, "present: the picture in the middle of the screen (BUNT_PRESENT_MIDDLE)");
        }
        *place = new;
    }
    drop(place);
    let buffers = new.map_or(size, |p| p.buffers);
    // (Windows stretches the buffers over the window, so a part of them is the same part of it.)
    let [w, h] = buffers.map(|n| n as f32);
    let place = crate::planes::aspect_viewport(buffers).filter(|_| is_16_9(size));
    picture_is_in_window(place.map(|v| [v.TopLeftX / w, v.TopLeftY / h, v.Width / w, v.Height / h]));
    buffers
}

/// Where in the window the picture is that was presented last, if there is black beside it: left, top, width and
/// height, as parts of the window's. For a picture of 16:9 alone: the ultrawide output's is as ever taken to fill it.
pub fn picture_in_window() -> Option<[f32; 4]> {
    *IN_WINDOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tells [`picture_in_window`]: each present does, and a test.
pub fn picture_is_in_window(part: Option<[f32; 4]>) {
    *IN_WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = part;
}

/// Left, top, width and height of the picture in `buffers`, if it does not fill them.
pub(crate) fn at(buffers: [u32; 2]) -> Option<[u32; 4]> {
    let place = *PLACE.lock().unwrap_or_else(|e| e.into_inner());
    place.filter(|p| p.buffers == buffers).map(|p| p.picture)
}

/// The size the picture has in `buffers`, for what goes by its shape.
pub(super) fn shown(buffers: [u32; 2]) -> [u32; 2] {
    at(buffers).map_or(buffers, |[_, _, w, h]| [w, h])
}

/// Windows did not make `buffers`: the next present asks for those it would have had before.
pub(super) fn not_made(buffers: [u32; 2]) {
    if at(buffers).is_some() {
        REFUSED.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_has_the_largest_place_of_its_shape_in_whole_pixels() {
        for (screen, size, place) in [
            ([1920, 1200], [1920, 1080], [0, 60, 1920, 1080]),
            ([2560, 1600], [2560, 1440], [0, 80, 2560, 1440]),
            ([3440, 1440], [2560, 1440], [440, 0, 2560, 1440]),
            ([5120, 1440], [2560, 1440], [1280, 0, 2560, 1440]),
            ([2560, 1080], [1920, 1080], [320, 0, 1920, 1080]),
            // 5:4 and 4:3, 52 rows above and 53 below, a screen on its side.
            ([1280, 1024], [1280, 720], [0, 152, 1280, 720]),
            ([1600, 1200], [1600, 900], [0, 150, 1600, 900]),
            ([1680, 1050], [1680, 945], [0, 52, 1680, 945]),
            ([1080, 1920], [1080, 608], [0, 656, 1080, 608]),
            // What the cap makes of 3840x2160 there.
            ([3840, 1600], [2844, 1600], [498, 0, 2844, 1600]),
            // A picture that is smaller than its place, or too large where nothing was cut.
            ([1920, 1200], [1280, 720], [0, 60, 1920, 1080]),
            ([3440, 1440], [3840, 2160], [440, 0, 2560, 1440]),
        ] {
            assert_eq!(middle(size, screen, screen), Some(place), "{size:?} on {screen:?}");
            let [x, y, w, h] = place;
            let (right, below) = (screen[0] - x - w, screen[1] - y - h);
            assert!(right.abs_diff(x) < 2 && below.abs_diff(y) < 2, "not in the middle of {screen:?}");
        }
    }

    #[test]
    fn a_screen_of_16_9_a_window_and_an_ultrawide_picture_are_left_as_they_were() {
        for screen in [[1280, 720], [1366, 768], [1920, 1080], [2560, 1440], [3840, 2160]] {
            for size in [[1280, 720], [1920, 1080], [3840, 2160]] {
                assert_eq!(middle(size, screen, screen), None);
            }
        }
        // A window, one that is as large but elsewhere (`client_and_screen`), one a row short.
        for client in [[1600, 1000], [0, 0], [1920, 1199], [1920, 1080]] {
            assert_eq!(middle([1920, 1080], client, [1920, 1200]), None);
        }
        for (size, screen) in [([3440, 1440], [3440, 1440]), ([1920, 804], [1920, 1200]), ([1920, 1200], [1920, 1200])] {
            assert_eq!(middle(size, screen, screen), None);
        }
    }

    /// In processes of their own, as the variables are read once: from the window to the place the planes are drawn at.
    #[test]
    fn the_planes_are_drawn_where_the_picture_has_its_place() {
        let drawn = |buffers| crate::planes::aspect_viewport(buffers).map(|v| [v.TopLeftX, v.TopLeftY, v.Width, v.Height]);
        // What buffers of the picture's shape need there, for Windows' stretch to put it right.
        let squeezed = Some([0.0, 54.0, 1920.0, 972.0]).map(|v| v.map(|n: f32| n.round()));
        const CAP: (&str, &str) = ("BUNT_PRESENT_CAP", "1");
        let ways = [vec![CAP], vec![CAP, ("BUNT_PRESENT_MIDDLE", "0")], vec![], vec![CAP, ("BUNT_STRETCH", "1")]];
        const CHILD: &str = "BUNT_TEST_MIDDLE_CHILD";
        let Ok(way) = std::env::var(CHILD) else {
            for (i, set) in ways.iter().enumerate() {
                let test = std::thread::current();
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                for name in ["BUNT_PRESENT_CAP", "BUNT_PRESENT_MIDDLE", "BUNT_STRETCH"] {
                    child.env_remove(name);
                }
                child.args(["--exact", test.name().unwrap()]).env(CHILD, i.to_string()).envs(set.iter().copied());
                let out = child.output().unwrap();
                let told = String::from_utf8_lossy(&out.stdout);
                assert!(out.status.success() && told.contains("1 passed"), "{set:?}: {told}{}", String::from_utf8_lossy(&out.stderr));
            }
            return;
        };
        let (acer, size) = ([1920, 1200], [1920, 1080]);
        let screen = |client| *shown_tests::SCREEN.lock().unwrap() = Some([client, acer]);
        let now = |buffers| drawn(buffers).map(|v| v.map(f32::round));
        screen(acer);
        if way != "0" {
            assert_eq!(super::buffers(size, true), size);
            assert_eq!(now(size), if way == "3" { None } else { squeezed });
            return;
        }
        assert_eq!((super::buffers(size, true), drawn(acer)), (acer, Some([0.0, 60.0, 1920.0, 1080.0])));
        assert_eq!(shown(acer), size);
        let told = |part: [f32; 4]| picture_in_window().is_some_and(|p| p.iter().zip(part).all(|(a, b)| (a - b).abs() < 1e-5));
        assert!(told([0.0, 0.05, 1.0, 0.9]));
        // Another size's buffers, as some pictures still wait for: as ever.
        assert_eq!((now(size), shown([1600, 900])), (squeezed, [1600, 900]));
        // Minimized it stays, and a window has buffers of the picture's size again.
        screen([0, 0]);
        assert_eq!((super::buffers(size, true), drawn(acer)), (acer, Some([0.0, 60.0, 1920.0, 1080.0])));
        screen([1600, 900]);
        assert_eq!((super::buffers(size, true), drawn(size), picture_in_window()), (size, None, None));
        // A swap chain that makes frames out of the buffers.
        screen(acer);
        assert_eq!((super::buffers(size, false), now(size)), (size, squeezed));
        assert!(told([0.0, 0.05, 1.0, 0.9]));
        // Windows did not make them: not asked for again. Nor does another failure turn it off.
        not_made(acer);
        assert_eq!(super::buffers(size, true), acer);
        not_made(acer);
        assert_eq!(super::buffers(size, true), size);
    }
}
