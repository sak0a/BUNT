//! What helps when the window cannot come or stays empty. There is no second launcher to open then, so this one asks in a
//! box of Windows, which needs neither WebView2 nor the page, and can start the game without a window.

use std::process::Command;
use std::time::Duration;

use crate::cli::{Line, Options};
use crate::files;
use crate::open;
use crate::start::windowless::{self, Direct};
use crate::text;
use crate::text::Text;
use crate::ui::{Kind, Question, Ui};

/// Microsoft's page for it. Nothing is downloaded from here.
const WEBVIEW: &str = "https://developer.microsoft.com/microsoft-edge/webview2/#download";
/// How long the page may take before the player is asked. It may still come after that, behind the question.
pub const PAGE_COMES: Duration = Duration::from_secs(12);
/// The same while the version before waits for this window. It takes the update back after 45 seconds, and an older one
/// can only do that once this program has ended.
pub const PAGE_COMES_AFTER_UPDATE: Duration = Duration::from_secs(30);

/// There is no WebView2 on this PC. Returns the exit code.
pub fn without_webview(line: &Line) -> u8 {
    match Direct::new().ask(webview_question()) {
        Some(0) => u8::from(open::browse(WEBVIEW).is_err()),
        Some(1) => windowless::run(&Line {
            options: Options {
                no_gui: true,
                ..line.options.clone()
            },
            ..Line::default()
        }),
        _ => 0,
    }
}

fn webview_question() -> Question {
    Question {
        kind: Kind::Error,
        lines: vec![text!("rescue.webview"), text!("rescue.webviewHow")],
        buttons: vec![
            text!("rescue.webviewPage"),
            text!("rescue.playWithout"),
            text!("ui.close"),
        ],
    }
}

/// An update to this version is taken back without WebView2, and the version before can only say that no window came. The
/// reason opens in Notepad: a box would keep this program open, and its file could not be replaced.
pub fn tell_updating() {
    let file = std::env::temp_dir().join("BUNT needs WebView2.txt");
    let lines = [text!("rescue.updateNeeds"), text!("rescue.webviewHow")];
    let mut lines: Vec<_> = lines.iter().map(Text::english).collect();
    lines.push(WEBVIEW.to_owned());
    let is_written = files::write_whole(&file, lines.join("\r\n\r\n").as_bytes()).is_ok();
    // tests/command_line.rs starts a debug build, and shall leave no window.
    if is_written && !cfg!(debug_assertions) {
        let _ = open::edit(&file);
    }
}

/// The page did not come. Ends this program when the player picks another way, and returns when they want to wait.
pub fn page_missing(options: &Options) {
    let Some(more) = way_on(options, Direct::new().ask(page_question(options))) else {
        return;
    };
    let started = std::env::current_exe()
        .and_then(|program| Command::new(program).args(words(options)).arg(more).spawn());
    if started.is_ok() {
        // Tauri may hang, so nothing is asked to close. No job runs: those begin with the page.
        std::process::exit(0);
    }
}

fn page_question(options: &Options) -> Question {
    let mut buttons = vec![text!("rescue.playWithout"), text!("rescue.wait")];
    if !options.plain_window {
        buttons.insert(0, text!("rescue.plain"));
    }
    let seconds = PAGE_COMES.as_secs();
    Question {
        kind: Kind::Warning,
        lines: vec![
            text!("rescue.empty", &seconds),
            match options.plain_window {
                true => text!("rescue.emptyPlain"),
                false => text!("rescue.emptyHow"),
            },
        ],
        buttons,
    }
}

/// How this program starts again after the answer to `page_question`.
fn way_on(options: &Options, answer: Option<usize>) -> Option<&'static str> {
    match (answer?, options.plain_window) {
        (0, false) => Some("-PlainWindow"),
        (1, false) | (0, true) => Some("-NoGui"),
        _ => None,
    }
}

/// What the command line said about every start, for the program that goes on.
fn words(options: &Options) -> Vec<&'static str> {
    [
        ("-Rx6700Test", options.rx6700_test),
        ("-MeshGuardTest", options.mesh_guard_test),
        ("-MeshLaneTest", options.mesh_lane_test),
    ]
    .into_iter()
    .filter_map(|(word, on)| on.then_some(word))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_answer_to_an_empty_window_is_what_its_button_says() {
        for plain_window in [false, true] {
            let options = Options {
                plain_window,
                mesh_guard_test: true,
                ..Options::default()
            };
            let buttons = page_question(&options).buttons;
            let ways: Vec<_> = (0..buttons.len())
                .map(|n| (buttons[n].key.as_str(), way_on(&options, Some(n))))
                .collect();
            let plain = ("rescue.plain", Some("-PlainWindow"));
            let others = [
                ("rescue.playWithout", Some("-NoGui")),
                ("rescue.wait", None),
            ];
            let all: Vec<_> = (!plain_window)
                .then_some(plain)
                .into_iter()
                .chain(others)
                .collect();
            assert_eq!(ways, all);
            assert_eq!(way_on(&options, None), None, "the box was closed");
            assert_eq!(words(&options), ["-MeshGuardTest"]);
        }
    }

    #[test]
    fn the_boxes_say_what_to_do_in_words_that_are_there() {
        let plain = Options {
            plain_window: true,
            ..Options::default()
        };
        for question in [
            webview_question(),
            page_question(&Options::default()),
            page_question(&plain),
        ] {
            // Three fit into a box of Windows.
            assert!((2..=3).contains(&question.buttons.len()));
            for text in question.lines.iter().chain(&question.buttons) {
                assert!(text.exists(), "{}", text.key);
            }
        }
        assert!(
            page_question(&plain).lines[0]
                .english()
                .contains("12 seconds")
        );
    }
}
