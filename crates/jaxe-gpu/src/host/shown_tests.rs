//! What a screen shows of a present: the whole of [`Host::present`] on the device that is there, with a swap chain of
//! the test's own that keeps what it is given, and Windows' stretch over the window worked out from that.

use std::ffi::c_void;

use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL, E_OUTOFMEMORY};
use windows::core::{GUID, HRESULT};

use super::*;

/// The window's client area and its screen, in place of those there are. 0 by 0: it is minimized.
pub(super) static SCREEN: Mutex<Option<[[u32; 2]; 2]>> = Mutex::new(None);

struct Chain {
    buffers: Vec<ID3D12Resource>,
    now: usize,
    refuses: bool,
    shown: Option<Image>,
}
static CHAIN: Mutex<Chain> = Mutex::new(Chain { buffers: Vec::new(), now: 0, refuses: false, shown: None });

fn chain() -> std::sync::MutexGuard<'static, Chain> {
    CHAIN.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, PartialEq)]
struct Image {
    size: [u32; 2],
    texels: Vec<u32>,
}

impl Image {
    fn of(size: [u32; 2], texel: impl Fn(u32, u32) -> u32) -> Image {
        Image { size, texels: (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y))).map(|(x, y)| texel(x, y)).collect() }
    }

    fn at(&self, x: u32, y: u32) -> u32 {
        self.texels[(y * self.size[0] + x) as usize]
    }

    /// As Windows stretches it over a window of `client`: each texel between the four nearest, by how near they are.
    /// (Eight bits a channel.)
    fn stretched(&self, client: [u32; 2]) -> Image {
        if self.size == client {
            return self.clone();
        }
        let [w, h] = self.size;
        let near = |at: u32, of: u32, n: u32| {
            let c = ((f64::from(at) + 0.5) * f64::from(n) / f64::from(of) - 0.5).clamp(0.0, f64::from(n - 1));
            (c as u32, (c as u32 + 1).min(n - 1), c.fract())
        };
        Image::of(client, |x, y| {
            let ((x0, x1, fx), (y0, y1, fy)) = (near(x, client[0], w), near(y, client[1], h));
            [0, 8, 16, 24].into_iter().fold(0, |texel, bit| {
                let c = |x, y| f64::from(self.at(x, y) >> bit & 255);
                let row = |y| c(x0, y) * (1.0 - fx) + c(x1, y) * fx;
                texel | ((row(y0) * (1.0 - fy) + row(y1) * fy).round() as u32) << bit
            })
        })
    }
}

fn targets(size: [u32; 2], format: DXGI_FORMAT) -> Vec<ID3D12Resource> {
    let desc = texture_desc(size, format, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
    (0..BUFFERS).map(|_| crate::dlssfg::texture(&desc, D3D12_RESOURCE_STATE_PRESENT).unwrap()).collect()
}

fn texture_desc(size: [u32; 2], format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: size[0].into(),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    }
}

extern "system" fn counted() -> u32 {
    1
}
extern "system" fn other() -> HRESULT {
    E_NOTIMPL
}
extern "system" fn query(_: *mut c_void, _: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: room for an interface, by the method's contract.
    unsafe { *out = std::ptr::null_mut() };
    E_NOINTERFACE
}
extern "system" fn current(_: *mut c_void) -> u32 {
    chain().now as u32
}
extern "system" fn buffer(_: *mut c_void, n: u32, _: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: as `query`'s. The caller owns what it gets.
    unsafe { *out = chain().buffers[n as usize].clone().into_raw() };
    HRESULT(0)
}
extern "system" fn resize(_: *mut c_void, _: u32, w: u32, h: u32, format: DXGI_FORMAT, _: u32) -> HRESULT {
    let mut chain = chain();
    if chain.refuses {
        return E_OUTOFMEMORY;
    }
    (chain.buffers, chain.now) = (targets([w, h], format), 0);
    HRESULT(0)
}
/// What is in `back`, a texture in the state for a present.
fn read(h: &Host, back: &ID3D12Resource) -> Image {
    let list = h.new_list().unwrap();
    // SAFETY: an open list, and a buffer in the state its last list left it in.
    let (buffer, footprint) = unsafe {
        let moved = |from, to| list.list.ResourceBarrier(&[transition(back, from, to)]);
        moved(D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_SOURCE);
        let read = crate::capture::read_back(&h.device, &list.list, back).unwrap();
        moved(D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_PRESENT);
        read
    };
    list.close();
    h.execute(&[&list]);
    let size = [footprint.Footprint.Width, footprint.Footprint.Height];
    let pitch = footprint.Footprint.RowPitch;
    let mut at = std::ptr::null_mut();
    // SAFETY: the copy has run, and its rows are as the footprint says.
    unsafe {
        buffer.Map(0, None, Some(&mut at)).unwrap();
        let image = Image::of(size, |x, y| at.cast::<u8>().add((y * pitch + x * 4) as usize).cast::<u32>().read());
        buffer.Unmap(0, None);
        image
    }
}
extern "system" fn shows(_: *mut c_void, _: u32, _: DXGI_PRESENT) -> HRESULT {
    let back = { let chain = chain(); chain.buffers[chain.now].clone() };
    let image = read(host().unwrap(), &back);
    let mut chain = chain();
    chain.shown = Some(image);
    chain.now = (chain.now + 1) % BUFFERS as usize;
    HRESULT(0)
}

/// `IDXGISwapChain3` as far as a present goes. (Not by `test_card::stand_in`: the device beside it is a real one.)
fn swap_chain() -> IDXGISwapChain3 {
    let mut methods = [other as *const c_void; 40];
    methods[0] = query as *const c_void;
    methods[1] = counted as *const c_void;
    methods[2] = counted as *const c_void;
    methods[8] = shows as *const c_void;
    methods[9] = buffer as *const c_void;
    methods[13] = resize as *const c_void;
    methods[36] = current as *const c_void;
    let object: *mut *const [*const c_void; 40] = Box::leak(Box::new(Box::leak(Box::new(methods)) as *const _));
    // SAFETY: an object whose first word is a table of the interface's methods, and which stays.
    unsafe { IDXGISwapChain3::from_raw(object.cast()) }
}

/// The presenter with that swap chain, as made for a picture of `size`.
fn present_to(h: &Host, size: [u32; 2], format: DXGI_FORMAT, plain: bool) {
    let copy = h.new_list().unwrap();
    copy.close();
    *chain() = Chain { buffers: targets(size, format), now: 0, refuses: false, shown: None };
    *h.presenter.lock().unwrap() = Some(Presenter {
        plain,
        schedule: frame_schedule::Schedule::new(h, false),
        latency: None,
        flags: DXGI_SWAP_CHAIN_FLAG(0),
        swap_chain: swap_chain(),
        width: size[0],
        height: size[1],
        format,
        copy,
        ahead: Vec::new(),
        panels: Vec::new(),
        lights: Default::default(),
        hwnd: HWND(std::ptr::null_mut()),
        meter: Meter::new(),
        follow: crate::hdr::Follow::new(),
    });
}

/// A plane of the title's with this in it.
fn plane(h: &Host, image: &Image, format: DXGI_FORMAT) -> std::sync::Arc<crate::resource::HostTexture> {
    let [w, t] = image.size;
    let texture = crate::dlssfg::texture(&texture_desc(image.size, format, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
    let pitch = (w * 4).next_multiple_of(256);
    let (upload, ptr) = h.upload_buffer(Pool::Upload, u64::from(pitch * t)).unwrap();
    let list = h.new_list().unwrap();
    // SAFETY: a mapped buffer of that many rows; both live until the list has run.
    unsafe {
        for (y, row) in image.texels.chunks_exact(w as usize).enumerate() {
            std::ptr::copy_nonoverlapping(row.as_ptr(), ptr.add(y * pitch as usize).cast(), row.len());
        }
        upload.Unmap(0, None);
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let footprint = D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: w, Height: t, Depth: 1, RowPitch: pitch };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&upload),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: footprint },
            },
        };
        list.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        list.list.ResourceBarrier(&[transition(&texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)]);
    }
    list.close();
    h.execute(&[&list]);
    std::sync::Arc::new(crate::resource::HostTexture::of_test(texture, crate::barriers::LAYOUT_COMMON))
}

const RGBA8: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const RGB10: DXGI_FORMAT = DXGI_FORMAT_R10G10B10A2_UNORM;

/// A picture that says of each texel whether it is there, and where: in its left third every second row is white, in
/// the middle one every second column, and in the right one each texel has a colour of its own.
fn lines([w, h]: [u32; 2], format: DXGI_FORMAT) -> Image {
    let bits = if format == RGB10 { 10 } else { 8 };
    let opaque = u32::MAX << (3 * bits);
    Image::of([w, h], |x, y| {
        opaque | match x * 3 / w {
            0 => (y & 1) * !opaque,
            1 => (x & 1) * !opaque,
            _ => (x ^ (y << 7) ^ (x * y)) & !opaque,
        }
    })
}

/// An interface's plane: nothing, but for thin lines that hide what is below them.
fn interface(size: [u32; 2]) -> Image {
    Image::of(size, |x, y| if x % 97 == 5 || y % 89 == 7 { 0xFF00_0000 | (x * 31 + y) } else { 0 })
}

/// Presents `planes` to a window of `client` on a `screen`, and what the swap chain showed then.
fn show(h: &Host, planes: &[std::sync::Arc<crate::resource::HostTexture>], client: [u32; 2], screen: [u32; 2]) -> Option<Image> {
    static FRAME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    *SCREEN.lock().unwrap() = Some([client, screen]);
    chain().shown = None;
    // (The cap looks for another monitor every 240 frames.)
    h.present(&planes[0], &planes[1..], [0, 0], FRAME.fetch_add(240, Ordering::Relaxed));
    // (`JAXE_DEFER_PRESENT` and its like are for Windows' own chain only: it has been shown.)
    chain().shown.take()
}

/// Runs the calling test in two processes of its own, with the picture in the middle and as it was before
/// (`JAXE_PRESENT_MIDDLE=0`), each with `set` too. In those: whether it is the first. What they printed otherwise.
fn both_ways(set: &[(&str, &str)]) -> Result<bool, [String; 2]> {
    const CHILD: &str = "JAXE_TEST_SHOWN";
    if let Ok(way) = std::env::var(CHILD) {
        return Ok(way == "1");
    }
    let test = std::thread::current();
    Err(["1", "0"].map(|way| {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child.args(["--ignored", "--exact", "--nocapture", test.name().unwrap()]);
        child.envs([("JAXE_PRESENT_CAP", "1"), ("JAXE_PRESENT_MIDDLE", way), (CHILD, way)]).envs(set.iter().copied());
        let out = child.output().unwrap();
        let told = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success() && told.contains("1 passed"), "{way}: {told}{}", String::from_utf8_lossy(&out.stderr));
        told
    }))
}

/// How many of a hundred texels of `picture` are on the screen where they belong, just as they are.
fn kept(picture: &Image, screen: &Image) -> f64 {
    let ([w, h], [sw, sh]) = (picture.size, screen.size);
    let (left, top) = ((sw - w) / 2, (sh - h) / 2);
    let all = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
    let whole = all.filter(|&(x, y)| picture.at(x, y) == screen.at(left + x, top + y)).count();
    whole as f64 * 100.0 / f64::from(w * h)
}

/// How much of a hundred is left on the screen of the difference between the [`lines`] of a picture of `size`, in its
/// left third from row to row and in its middle one from column to column.
fn contrast([w, h]: [u32; 2], screen: &Image) -> [f64; 2] {
    let (left, top) = ((screen.size[0] - w) / 2, (screen.size[1] - h) / 2);
    let c = |x: u32, y: u32| f64::from(screen.at(left + x, top + y) & 255);
    let mean = |from: u32, next: fn(u32, u32) -> (u32, u32)| {
        let all = (1..h - 2).flat_map(|y| (from + 2..from + w / 3 - 2).map(move |x| (x, y)));
        let (sum, n) = all.fold((0.0, 0.0), |(sum, n), (x, y)| {
            let (x2, y2) = next(x, y);
            (sum + (c(x, y) - c(x2, y2)).abs(), n + 1.0)
        });
        sum / n / 2.55
    };
    [mean(0, |x, y| (x, y + 1)), mean(w / 3 + 1, |x, y| (x + 1, y))]
}

#[test]
#[ignore = "requires a D3D12 host"]
fn every_pixel_of_the_picture_reaches_a_screen_of_another_shape() {
    let Ok(now) = both_ways(&[]) else { return };
    let h = host().unwrap();
    for (screen, size, format) in [
        ([1920, 1200], [1920, 1080], RGBA8),
        ([1920, 1200], [1920, 1080], RGB10),
        ([3440, 1440], [2560, 1440], RGBA8),
        ([1280, 1024], [1280, 720], RGBA8),
        // (52 rows above and 53 below.)
        ([1680, 1050], [1680, 945], RGBA8),
    ] {
        let picture = lines(size, format);
        let planes = [plane(h, &picture, format)];
        present_to(h, size, format, true);
        let shown = show(h, &planes, screen, screen).unwrap();
        if format == RGB10 && !now {
            continue;
        }
        let on_screen = shown.stretched(screen);
        let kept = kept(&picture, &on_screen);
        let [rows, columns] = contrast(size, &on_screen);
        println!(
            "{size:?} on {screen:?}: buffers {:?}, {kept:.1} % of the texels are on the screen as they are. Of the contrast \
             between lines one texel wide {rows:.1} % are left from row to row and {columns:.1} % from column to column",
            shown.size
        );
        if !now {
            // The fault, as it was: the lines of one texel are gone in the direction that was scaled.
            assert!(shown.size == size && kept < 72.0);
            continue;
        }
        assert_eq!((shown.size, kept), (screen, 100.0));
        let [left, top] = [0, 1].map(|i| (screen[i] - size[i]) / 2);
        let black = picture.at(0, 0);
        let inside = |x: u32, y: u32| x.wrapping_sub(left) < size[0] && y.wrapping_sub(top) < size[1];
        let beside = Image::of(screen, |x, y| if inside(x, y) { on_screen.at(x, y) } else { black });
        assert!(beside == on_screen, "something beside the picture");
        if format == RGB10 {
            continue;
        }
        // The title's interface as a plane of its own lies where it belongs as well.
        let over = interface(size);
        let planes = [planes[0].clone(), plane(h, &over, format)];
        let both = Image::of(size, |x, y| if over.at(x, y) == 0 { picture.at(x, y) } else { over.at(x, y) });
        assert!(self::kept(&both, &show(h, &planes, screen, screen).unwrap()) == 100.0);
    }
}

/// A picture of twice the size each way: every pixel is the mean of its four, as on a screen of 16:9.
#[test]
#[ignore = "requires a D3D12 host"]
fn a_larger_picture_is_scaled_down_once() {
    let Ok(now) = both_ways(&[]) else { return };
    let h = host().unwrap();
    let picture = lines([2560, 1440], RGBA8);
    let planes = [plane(h, &picture, RGBA8)];
    let mut worst = [[1280, 720], [1280, 1024]].map(|screen| {
        present_to(h, [1280, 720], RGBA8, true);
        let shown = show(h, &planes, screen, screen).unwrap().stretched(screen);
        let top = (screen[1] - 720) / 2;
        let off = |x: u32, y: u32, bit: u32| {
            let c = |x, y| picture.at(x, y) >> bit & 255;
            let mean = (c(x * 2, y * 2) + c(x * 2 + 1, y * 2) + c(x * 2, y * 2 + 1) + c(x * 2 + 1, y * 2 + 1)) as f64 / 4.0;
            (f64::from(shown.at(x, top + y) >> bit & 255) - mean).abs()
        };
        (0..720).flat_map(|y| (0..1280).map(move |x| (x, y))).flat_map(|(x, y)| [0, 8, 16].map(|bit| off(x, y, bit))).fold(0.0, f64::max)
    });
    println!("off the mean of four by {worst:?} at most");
    assert!(worst[0] <= 1.0);
    if !now {
        assert!(worst[1] > 50.0);
        worst[1] = 0.0;
    }
    assert!(worst[1] <= 1.0);
}

/// Each way a present puts its planes together, HDR10 and turned by the frame warp among them: in the middle of the
/// screen it gives what it gives on a screen of the picture's shape, to the bit. (Where nothing falls on a texel's
/// centre, turned or under an interface of half the size, the card may round a place to the next of the 256 between
/// two texels.)
#[test]
#[ignore = "requires a D3D12 host"]
fn every_kind_of_scene_is_in_the_middle_as_on_a_screen_of_its_shape() {
    use crate::hdr::{Out, Space};
    if both_ways(&[]) != Ok(true) {
        return;
    }
    let h = host().unwrap();
    let (screen, size) = ([1280, 800], [1280, 720]);
    let (eight, ten) = (plane(h, &lines(size, RGBA8), RGBA8), plane(h, &lines(size, RGB10), RGB10));
    let over = plane(h, &interface([640, 360]), RGBA8);
    let warp = crate::framewarp::shader_constants(0.03, -0.01, 16.0 / 9.0, 1.0, 0.02);
    let bare = (&ten.texture, RGB10, Space::Pq2020);
    let hud = Some((&over.texture, RGBA8, Space::Gamma22));
    for (name, format, base, over, out, turned) in [
        ("SDR", RGBA8, (&eight.texture, RGBA8, Space::Gamma22), None, None, false),
        ("SDR, turned", RGBA8, (&eight.texture, RGBA8, Space::Gamma22), None, None, true),
        ("HDR10 as it is", RGB10, bare, None, Some(Out::Pq), false),
        ("HDR10 under an interface", RGB10, bare, hud, Some(Out::Pq), false),
        ("HDR10 under an interface, turned", RGB10, bare, hud, Some(Out::Pq), true),
        ("HDR10 down to SDR", RGB10, bare, hud, Some(Out::Sdr), false),
    ] {
        let drawn = |buffers: [u32; 2]| {
            *SCREEN.lock().unwrap() = Some([buffers; 2]);
            assert_eq!(middle::buffers(size, true), buffers);
            let back = targets(buffers, format).remove(0);
            let list = h.new_list().unwrap();
            let warp = turned.then_some(crate::framewarp::Draw { constants: &warp, hud_free: None });
            let scene = crate::planes::Scene::new(base, over, out, Some(buffers), warp);
            let moved = |from, to| {
                // SAFETY: an open list and a texture that is in the state given.
                unsafe { list.list.ResourceBarrier(&[transition(&back, from, to)]) };
            };
            moved(D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET);
            assert!(scene.record(h, &list.list, &back, buffers, format));
            moved(D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PRESENT);
            list.close();
            h.execute(&[&list]);
            read(h, &back)
        };
        let (own, other) = (drawn(size), drawn(screen));
        let (bits, most) = if format == RGB10 { ([0, 10, 20], 1023) } else { ([0, 8, 16], 255) };
        let step = |a: u32, b: u32| bits.map(|bit| (a >> bit & most).abs_diff(b >> bit & most)).into_iter().max().unwrap();
        let all = (0..720).flat_map(|y| (0..1280).map(move |x| (x, y)));
        let steps: Vec<u32> = all.map(|(x, y)| step(own.at(x, y), other.at(x, y + 40))).collect();
        let (apart, worst) = (steps.iter().filter(|&&s| s != 0).count(), *steps.iter().max().unwrap());
        println!("{name}: {apart} of {} texels are not the same, by {worst} at most", steps.len());
        let rounding = (turned || over.is_some()) && worst * 50 <= most && apart * 1000 <= steps.len();
        assert!(worst == 0 || rounding, "{name}");
        assert!(own.at(100, 300) != own.at(100, 301), "{name}: nothing was drawn");
    }
}

/// What was shown right before is shown as it was, to the byte.
#[test]
#[ignore = "requires a D3D12 host"]
fn a_screen_of_the_pictures_shape_and_a_window_show_what_they_did() {
    let case = |h: &Host, client: [u32; 2], screen: [u32; 2], size: [u32; 2], plain: bool| {
        let planes = [plane(h, &lines(size, RGBA8), RGBA8), plane(h, &interface([1280, 720]), RGBA8)];
        present_to(h, size, RGBA8, plain);
        let shown = show(h, &planes, client, screen).unwrap();
        let bytes: Vec<u8> = shown.texels.iter().flat_map(|t| t.to_le_bytes()).collect();
        println!("shown {client:?} on {screen:?} of {size:?}, {plain}: {:?} {}", shown.size, blake3::hash(&bytes));
        shown.size
    };
    let told = |ways: [String; 2]| {
        let [now, before] = ways.map(|all| all.lines().filter(|l| l.contains("shown [")).map(|l| l[l.find("shown [").unwrap()..].to_owned()).collect::<Vec<_>>());
        assert!(!now.is_empty());
        assert_eq!(now, before);
        now.iter().for_each(|l| println!("{l}"));
    };
    match both_ways(&[]) {
        Err(ways) => told(ways),
        Ok(_) if caps() => {
            let h = host().unwrap();
            // Screens of 16:9, with a picture of their size, a larger and a smaller one.
            for screen in [[1280, 720], [1366, 768], [1920, 1080]] {
                for size in [[1280, 720], [1920, 1080]] {
                    case(h, screen, screen, size, true);
                }
            }
            // Windows, one of them over all of the width, and one that is as large as the screen but elsewhere.
            for client in [[1600, 900], [1100, 1000], [1920, 1150], [0, 0]] {
                case(h, client, [1920, 1200], [1920, 1080], true);
            }
            // The ultrawide output on its screen and on another.
            case(h, [1720, 720], [1720, 720], [1720, 720], true);
            case(h, [1920, 1200], [1920, 1200], [1920, 804], true);
            // A swap chain that makes frames out of the buffers.
            assert_eq!(case(h, [1920, 1200], [1920, 1200], [1920, 1080], false), [1920, 1080]);
        }
        Ok(_) => {
            assert_eq!(case(host().unwrap(), [1920, 1200], [1920, 1200], [1920, 1080], true), [1920, 1080]);
        }
    }
    if std::env::var_os("JAXE_TEST_SHOWN").is_none()
        && let Err(ways) = both_ways(&[("JAXE_PRESENT_CAP", "0")])
    {
        told(ways);
    }
}

/// What the mouse goes by is where the picture shows in the window, with the picture in the middle and as it was before.
#[test]
#[ignore = "requires a D3D12 host"]
fn the_mouse_is_told_where_the_picture_shows() {
    if both_ways(&[]).is_err() {
        return;
    }
    let h = host().unwrap();
    let size = [1280, 720];
    let planes = [plane(h, &lines(size, RGBA8), RGBA8)];
    for (client, screen, plain) in [
        ([1280, 800], [1280, 800], true),
        ([1720, 720], [1720, 720], true),
        // A swap chain that makes frames out of the buffers, windows, and two that the picture fills.
        ([1280, 800], [1280, 800], false),
        ([1000, 800], [1920, 1200], true),
        ([1500, 700], [1920, 1200], false),
        ([1280, 720], [1280, 720], true),
        ([1600, 900], [1920, 1200], true),
    ] {
        present_to(h, size, RGBA8, plain);
        let shown = show(h, &planes, client, screen).unwrap().stretched(client);
        let lit = |x: u32, y: u32| shown.at(x, y) & 0xFF_FFFF != 0 && [0, 8, 16].iter().any(|bit| shown.at(x, y) >> bit & 255 > 90);
        let all = || (0..client[1]).flat_map(|y| (0..client[0]).map(move |x| (x, y))).filter(|&(x, y)| lit(x, y));
        let ends = [all().map(|p| p.0).min(), all().map(|p| p.1).min(), all().map(|p| p.0 + 1).max(), all().map(|p| p.1 + 1).max()];
        let [left, top, wide, high] = crate::picture_in_window().unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let [w, t] = client.map(|n| n as f32);
        let told = [left * w, top * t, (left + wide) * w, (top + high) * t];
        println!("{client:?} on {screen:?}, {plain}: told {told:?}, shown {ends:?}");
        assert!(ends.iter().zip(told).all(|(end, told)| (end.unwrap() as f32 - told).abs() < 1.5));
        assert_eq!(crate::picture_in_window().is_some(), client[0] * 9 != client[1] * 16);
    }
    // The ultrawide output is as ever taken to fill the window, on whatever screen.
    let wide = [plane(h, &lines([1280, 540], RGBA8), RGBA8)];
    for client in [[1280, 800], [1280, 540]] {
        present_to(h, [1280, 540], RGBA8, true);
        show(h, &wide, client, client).unwrap();
        assert_eq!(crate::picture_in_window(), None);
    }
}

/// From one window to the next, as somebody changes it in play.
#[test]
#[ignore = "requires a D3D12 host"]
fn the_buffers_follow_the_window() {
    if both_ways(&[]) != Ok(true) {
        return;
    }
    let h = host().unwrap();
    let picture = [1280, 720];
    let planes = [plane(h, &lines(picture, RGBA8), RGBA8)];
    present_to(h, picture, RGBA8, true);
    let size = |client, screen| show(h, &planes, client, screen).map(|image| image.size);
    let (acer, wide) = ([1280, 800], [1720, 720]);
    assert_eq!(size([1000, 600], acer), Some(picture));
    assert_eq!(size(acer, acer), Some(acer));
    // Minimized, and back.
    assert_eq!(size([0, 0], acer), Some(acer));
    assert_eq!(size(acer, acer), Some(acer));
    // Another screen, one of 16:9, a window again.
    assert_eq!(size(wide, wide), Some(wide));
    assert_eq!(size([1920, 1080], [1920, 1080]), Some(picture));
    assert_eq!(size([900, 700], wide), Some(picture));
    // Windows does not make them: that frame is lost, and those there are go on.
    chain().refuses = true;
    assert_eq!(size(acer, acer), None);
    assert_eq!(size(acer, acer), Some(picture));
    chain().refuses = false;
    assert_eq!(size(acer, acer), Some(picture));
}

/// The window itself, with no swap chain: covering its screen it is told as large as that in the screen's own pixels,
/// whatever the desktop's scale, and not before or after.
#[test]
#[ignore = "requires a desktop"]
fn a_window_over_its_screen_is_told_so_at_any_scale() {
    let hwnd = window(800, 450).unwrap();
    SHOWN_IN.store(hwnd.0 as usize, Ordering::Release);
    let until = |wanted: bool| {
        // SAFETY: a message of ours to our window.
        unsafe { PostMessageW(Some(hwnd), if wanted { WM_APP_BORDERLESS } else { WM_SYSKEYDOWN }, WPARAM(0x0D), LPARAM(1 << 29)).unwrap() };
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let [client, screen] = window_sample::client_and_screen().unwrap();
            if (client == screen) == wanted {
                return [client, screen];
            }
        }
        panic!("{:?}", window_sample());
    };
    let [client, screen] = window_sample::client_and_screen().unwrap();
    assert_ne!(client, screen);
    assert_eq!(until(true), [screen; 2]);
    assert_eq!(Some(screen), monitor_pixels());
    println!("{}", window_sample().unwrap());
    until(false);
}

/// Many changes one after another, as a player makes them: the window over its screen, a window, another screen,
/// minimized, another output size, a 4K interface plane on top, another format, and at the end a swap chain that refuses.
/// After each: the picture is where a 16:9 picture belongs in the window, and there is nothing but black beside it.
#[test]
#[ignore = "requires a D3D12 host"]
fn no_order_of_changes_leaves_the_picture_out_or_something_beside_it() {
    if both_ways(&[]).is_err() {
        return;
    }
    let h = host().unwrap();
    let screens = [[320, 200], [430, 180], [640, 180], [256, 204], [320, 180], [640, 360], [180, 320], [683, 384]];
    let sizes = [[320, 180], [640, 360], [256, 144]];
    let paint = |format, size| Image::of(size, |_, _| if format == RGB10 { 0xC000_0000 | 600 << 20 | 500 << 10 | 700 } else { 0xFF50_90C0 });
    let bases: Vec<_> = [RGBA8, RGB10].into_iter().flat_map(|f| sizes.map(|s| (f, s, plane(h, &paint(f, s), f)))).collect();
    let clear = plane(h, &Image::of([640, 360], |_, _| 0), RGBA8);
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as usize % n
    };
    present_to(h, sizes[0], RGBA8, true);
    let (mut seen, mut middles) = (0, 0);
    for step in 0..400 {
        if step == 340 {
            chain().refuses = true;
        }
        if step == 350 {
            chain().refuses = false;
        }
        let screen = screens[next(screens.len())];
        let client = match next(6) {
            0 => [0, 0],
            1 => [next(300) as u32 + 120, next(200) as u32 + 100],
            _ => screen,
        };
        let (format, size, base) = &bases[next(bases.len())];
        let mut planes = vec![base.clone()];
        if next(3) == 0 {
            planes.push(clear.clone());
        }
        let Some(shown) = show(h, &planes, client, screen) else {
            assert!((340..350).contains(&step), "step {step}: nothing was shown");
            continue;
        };
        if client == [0, 0] || (340..350).contains(&step) {
            continue;
        }
        seen += 1;
        middles += u32::from(shown.size == client && client != *size);
        // The largest place of 16:9 in the window, in the buffers' own pixels.
        let [cw, ch] = client.map(f64::from);
        let scale = (cw / 16.0).min(ch / 9.0);
        let [pw, ph] = if (cw / ch * 9.0 / 16.0 - 1.0).abs() < 0.01 { [cw, ch] } else { [16.0 * scale, 9.0 * scale] };
        let [bw, bh] = shown.size.map(f64::from);
        let (x0, x1) = ((cw - pw) / 2.0 / cw * bw, (cw + pw) / 2.0 / cw * bw);
        let (y0, y1) = ((ch - ph) / 2.0 / ch * bh, (ch + ph) / 2.0 / ch * bh);
        let what = format!("step {step}: {size:?} {format:?} in {client:?} on {screen:?}, buffers {:?}", shown.size);
        for y in 0..shown.size[1] {
            for x in 0..shown.size[0] {
                let (fx, fy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let by = (fx - x0).min(x1 - fx).min(fy - y0).min(y1 - fy);
                let rgb = shown.at(x, y) & if *format == RGB10 { 0x3FFF_FFFF } else { 0xFF_FFFF };
                if by < -2.0 {
                    assert_eq!(rgb, 0, "{what}: {x}, {y} is not black");
                } else if by > 2.0 {
                    assert!(rgb != 0, "{what}: {x}, {y} is black");
                }
            }
        }
        // The mouse is told the same place.
        let told = crate::picture_in_window().unwrap_or([0.0, 0.0, 1.0, 1.0]).map(f64::from);
        let place = [(cw - pw) / 2.0, (ch - ph) / 2.0, pw, ph];
        let off = [told[0] * cw, told[1] * ch, told[2] * cw, told[3] * ch].iter().zip(place).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(off < 1.5, "{what}: the mouse is told {told:?}, the picture is at {place:?}");
    }
    println!("{seen} pictures looked at, {middles} of them in buffers of the window's size");
}
