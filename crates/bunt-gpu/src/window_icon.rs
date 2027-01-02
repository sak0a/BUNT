//! Window icons from the selected title's package.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::OnceLock;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromFile, GdipCreateHICONFromBitmap, GdipDisposeImage, GdiplusShutdown,
    GdiplusStartup, GdiplusStartupInput, Ok as GDIP_OK,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CopyImage, DestroyIcon, GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL, IMAGE_FLAGS, IMAGE_ICON,
    SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT,
    SYSTEM_METRICS_INDEX, SendMessageTimeoutW, WM_SETICON,
};
use windows::core::PCWSTR;

const FILE_NAME: &str = "xbs_logo_480.png";

// Every game window borrows these handles. A process runs one title, so keep
// them alive until exit, including across window recreation.
static TITLE_ICONS: OnceLock<Option<WindowIcons>> = OnceLock::new();

/// Load the optional package logo before the title starts creating windows.
pub fn load_title_icon(title_dir: &Path) {
    TITLE_ICONS.get_or_init(|| WindowIcons::load(&title_dir.join(FILE_NAME)));
}

pub(super) fn apply(hwnd: HWND) {
    if let Some(Some(icons)) = TITLE_ICONS.get() {
        icons.apply(hwnd);
    }
}

pub(super) fn apply_to_existing(hwnd: HWND) {
    if let Some(Some(icons)) = TITLE_ICONS.get() {
        // WM_SETICON is synchronous. A title window may be waiting for the
        // presenting thread, so let another thread deliver the messages.
        let handle = hwnd.0 as usize;
        let _ = std::thread::Builder::new()
            .name("bunt-window-icon".into())
            .spawn(move || icons.apply(HWND(handle as *mut _)));
    }
}

struct WindowIcons {
    large: Icon,
    small: Option<Icon>,
}

impl WindowIcons {
    fn apply(&self, hwnd: HWND) {
        let small = self.small.as_ref().unwrap_or(&self.large);
        for (size, icon) in [(ICON_BIG, &self.large), (ICON_SMALL, small)] {
            // SAFETY: these icon handles live as long as any window borrows them.
            let sent = unsafe {
                SendMessageTimeoutW(
                    hwnd,
                    WM_SETICON,
                    WPARAM(size as usize),
                    LPARAM(icon.0 as isize),
                    SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                    1000,
                    None,
                )
            };
            if sent.0 == 0 {
                break;
            }
        }
    }

    fn load(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        // SAFETY: the UTF-16 path is terminated and the output slots are writable.
        // The bitmap is disposed before shutdown. The HICON has independent ownership.
        let source = unsafe {
            let mut token = 0;
            if GdiplusStartup(&mut token, &input, null_mut()) != GDIP_OK {
                return None;
            }
            let mut bitmap = null_mut();
            let mut icon = HICON::default();
            if GdipCreateBitmapFromFile(PCWSTR(path.as_ptr()), &mut bitmap) == GDIP_OK {
                let _ = GdipCreateHICONFromBitmap(bitmap, &mut icon);
                let _ = GdipDisposeImage(bitmap.cast());
            }
            GdiplusShutdown(token);
            (!icon.is_invalid()).then(|| Icon(icon.0 as usize))
        }?;
        let small = source.scaled(SM_CXSMICON, SM_CYSMICON);
        let large = source.scaled(SM_CXICON, SM_CYICON).unwrap_or(source);
        Some(Self { large, small })
    }
}

// Store the opaque Win32 handle as an integer so it can be shared across
// window threads without giving the handle the semantics of a Rust pointer.
struct Icon(usize);

impl Icon {
    fn scaled(&self, width: SYSTEM_METRICS_INDEX, height: SYSTEM_METRICS_INDEX) -> Option<Self> {
        // SAFETY: self owns a live icon. Zero flags request a new, owned copy.
        unsafe {
            CopyImage(
                HANDLE(self.0 as *mut _),
                IMAGE_ICON,
                GetSystemMetrics(width),
                GetSystemMetrics(height),
                IMAGE_FLAGS(0),
            )
        }
        .ok()
        .map(|icon| Self(icon.0 as usize))
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: self owns the handle returned by GDI+ or CopyImage.
        let _ = unsafe { DestroyIcon(HICON(self.0 as *mut _)) };
    }
}

#[cfg(test)]
#[test]
fn package_png_supplies_both_window_icons() {
    use std::time::{Duration, Instant};
    use std::{env, fs};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, MSG, PM_NOREMOVE, PeekMessageW, SendMessageW,
        WINDOW_EX_STYLE, WM_GETICON, WS_OVERLAPPED,
    };
    use windows::core::w;

    let dir = env::temp_dir().join(format!("bunt-window-icon-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join(FILE_NAME);
    assert!(WindowIcons::load(&path).is_none());
    fs::write(&path, b"invalid PNG").unwrap();
    assert!(WindowIcons::load(&path).is_none());
    let row = [0, 255, 0].repeat(480);
    let mut raw = Vec::with_capacity(480 * (1 + row.len()));
    for _ in 0..480 {
        raw.push(0); // PNG row filter: none.
        raw.extend_from_slice(&row);
    }
    fs::write(&path, crate::capture::encode_rgb(480, 480, &raw).unwrap()).unwrap();
    load_title_icon(&dir);
    fs::remove_file(&path).unwrap();
    fs::remove_dir(&dir).unwrap();

    for own_thread in [true, false] {
        // SAFETY: the system class creates a disposable hidden window on this thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Icon test"),
                WS_OVERLAPPED,
                0,
                0,
                64,
                64,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let get_icons = || {
            [ICON_BIG, ICON_SMALL].map(|size| {
                // SAFETY: the window is still live and belongs to this thread.
                unsafe { SendMessageW(hwnd, WM_GETICON, Some(WPARAM(size as usize)), None).0 }
            })
        };
        let default_icons = get_icons();
        if own_thread {
            apply(hwnd);
        } else {
            apply_to_existing(hwnd);
            let deadline = Instant::now() + Duration::from_secs(2);
            while get_icons()
                .into_iter()
                .zip(default_icons)
                .any(|(icon, default)| icon == default)
                && Instant::now() < deadline
            {
                // SAFETY: dispatches pending sent messages on the window's thread.
                unsafe {
                    let _ = PeekMessageW(&mut MSG::default(), Some(hwnd), 0, 0, PM_NOREMOVE);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let icons = get_icons();
        // SAFETY: destroy the window on the thread that created it.
        unsafe { DestroyWindow(hwnd) }.unwrap();
        for (icon, default_icon) in icons.into_iter().zip(default_icons) {
            assert_ne!(icon, 0, "owning window thread: {own_thread}");
            assert_ne!(icon, default_icon, "owning window thread: {own_thread}");
        }
    }
}
