//! BUNT.exe: a window over an install's `bunt.ini`, and the same work without one. `launcher/README.md` says where things
//! are, `launcher/DECISIONS.md` why they are so.

pub mod cli;
pub mod ctx;
pub mod files;
pub mod hardware;
pub mod ini;
pub mod install;
pub mod launch;
pub mod pairs;
pub mod schema;
pub mod settings;
pub mod shaders;
pub mod store;
pub mod testing;
pub mod text;
pub mod transfer;
pub mod ui;

mod actions;
mod addons;
mod backdrops;
mod backend;
mod controls;
mod fixes;
mod job;
mod layout_bridge;
mod layouts;
mod mcp;
mod net;
mod neural;
mod open;
mod play;
mod process;
mod reports;
mod rescue;
mod saves;
mod start;
mod themes;
mod title;
mod tune;
mod updates;
mod window;

use std::process::ExitCode;
use std::time::Duration;

use tauri::{Manager, RunEvent, WindowEvent};

use backend::Backend;
use cli::Line;
use install::{Install, ROOT_VARIABLE};

/// How long a job may take to stop when the launcher closes, so that it does not leave half of its work.
const STOPPING: Duration = Duration::from_secs(15);

/// There is no BUNT for macOS, so there the window shows sample data and has no backend. With an install named for
/// development it works on that one's files, which allows testing them without Windows.
fn is_preview() -> bool {
    cfg!(target_os = "macos") && std::env::var_os(ROOT_VARIABLE).is_none()
}

/// Tells the backend about files over the window. On its own thread, one after the other: the program the files come from
/// waits for the window's answer.
#[cfg(windows)]
fn hear(app: tauri::AppHandle) -> impl Fn(tauri::DragDropEvent) + 'static {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for event in told {
            if let Some(backend) = app.try_state::<Backend>() {
                backend.drag(&event);
            }
        }
    });
    move |event| {
        let _ = tell.send(event);
    }
}

/// Asks the player what to do when the page does not come. In a debug build the dev server can take as long as it likes.
fn watch_page(app: tauri::AppHandle, options: cli::Options) {
    if cfg!(debug_assertions) {
        return;
    }
    let awaited = updates::ready::is_awaited();
    let limit = match awaited {
        true => rescue::PAGE_COMES_AFTER_UPDATE,
        false => rescue::PAGE_COMES,
    };
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        if app.try_state::<Backend>().is_some_and(|b| b.shows()) {
            return;
        }
        if awaited {
            std::process::exit(1);
        }
        rescue::page_missing(&options);
    });
}

pub fn run() -> ExitCode {
    // Before anything reads a switch. Whoever starts the engine from here names today's.
    bunt_names::switches::adopt();
    let words = std::env::args_os().skip(1);
    let words: Vec<_> = words
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    if let [flag, scope] = words.as_slice()
        && flag.eq_ignore_ascii_case("-Mcp")
        && scope.eq_ignore_ascii_case("Layout")
    {
        return mcp::serve::run_layout().into();
    }
    if let Some(level) = cli::mcp(&words) {
        return mcp::serve::run(level).into();
    }
    let preview = is_preview();
    let line = if preview {
        Line::default()
    } else {
        let line = Line::parse(words);
        match start::windowless::check(line) {
            Ok(line) => {
                if line.options.default_theme {
                    themes::default_theme();
                }
                if line.is_windowless() {
                    return start::windowless::run(&line).into();
                }
                line
            }
            Err(code) => return code.into(),
        }
    };
    if !preview && tauri::webview_version().is_err() {
        // The launcher that waits takes its update back once this program has ended.
        if updates::ready::is_awaited() {
            rescue::tell_updating();
            return ExitCode::FAILURE;
        }
        return rescue::without_webview(&line).into();
    }
    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());
    // Sharing a local layout also works in the sample-data preview, without a game backend.
    let builder = if preview {
        builder.invoke_handler(tauri::generate_handler![
            layout_bridge::play_layout_sync,
            layouts::import_play_layout,
            layouts::export_play_layout,
        ])
    } else {
        builder.invoke_handler(tauri::generate_handler![
            layout_bridge::play_layout_sync,
            layouts::import_play_layout,
            layouts::export_play_layout,
            backend::boot,
            backend::save_settings,
            backend::open_item,
            backend::run,
            backend::answer,
            backend::cancel,
        ])
    };
    builder
        .setup(move |app| {
            let install = if preview { None } else { Install::find() };
            let title = install
                .as_ref()
                .map_or_else(|| "BUNT".to_owned(), |i| format!("BUNT {}", i.version()));
            let theme = install
                .as_ref()
                .and_then(|i| std::fs::read(i.ini()).ok())
                .map(|bytes| {
                    settings::Settings::read(&ini::Document::decode(&bytes))
                        .get("Theme")
                        .to_owned()
                })
                .unwrap_or_default();
            // Before the window, which asks for it at once.
            if !preview {
                app.manage(Backend::new(
                    install,
                    line.options.clone(),
                    app.handle().clone(),
                ));
            }
            // Before the window: making it can also hang.
            if !preview {
                watch_page(app.handle().clone(), line.options.clone());
            }
            let _window = window::create(app, &title, &theme, preview, line.options.plain_window)?;
            #[cfg(windows)]
            if !preview {
                window::files::receive(&_window, hear(app.handle().clone()));
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the launcher's window could not be opened")
        .run(|app, event| match event {
            RunEvent::WindowEvent {
                event: WindowEvent::CloseRequested { .. },
                ..
            }
            | RunEvent::ExitRequested { .. } => window::remember(app),
            // Files over the window. The page does not listen for them: Rust picks what to do with the paths. On Windows
            // they come from `window::files`.
            RunEvent::WindowEvent {
                event: WindowEvent::DragDrop(event),
                ..
            } => {
                if let Some(backend) = app.try_state::<Backend>() {
                    backend.drag(&event);
                }
            }
            RunEvent::Exit => {
                if let Some(backend) = app.try_state::<Backend>() {
                    backend.close(STOPPING);
                }
            }
            _ => {}
        });
    ExitCode::SUCCESS
}
