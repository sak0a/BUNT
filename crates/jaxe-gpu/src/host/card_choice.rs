//! Which of the PC's graphics cards the host device is made on ([`super::select_host_device`]).
//!
//! Windows lists them, the strongest first, and the first one fit for the engine is taken. One that
//! lacks something is passed over: a laptop's processor graphics can be newer than its card.
//!
//! A card that is there and does not open is something else. After a hang an RX 9070 XT stayed in the
//! list, and every attempt to open it failed with "not enough memory resources" until Windows was
//! restarted. The next card in the list was the processor's graphics with 485 MB. The game started on it,
//! lost the device after some seconds, and the pipelines kept for the real card were written over
//! meanwhile. So then there is no start ([`choose`]), and the player is told what helps.

use std::sync::OnceLock;

use windows::Win32::Graphics::Dxgi::{DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_REMOTE, DXGI_ERROR_UNSUPPORTED};
use windows::core::{Error, HRESULT};

/// `JAXE_ADAPTER`: a part of a card's name. Only cards with it are tried, if there is one.
const SWITCH: &str = "JAXE_ADAPTER";

/// What the choice goes by of a card in Windows' list.
#[derive(Clone, Debug, Default)]
pub(super) struct Card {
    /// PCI vendor and device.
    id: [u32; 2],
    remote: bool,
    /// Bytes of its own.
    memory: u64,
    pub(super) name: String,
}

impl Card {
    /// `place`: its place in the list, for one that does not say what it is.
    pub(super) fn of(desc: Option<&DXGI_ADAPTER_DESC1>, place: usize) -> Card {
        let Some(desc) = desc else {
            return Card { name: format!("adapter #{place}"), ..Card::default() };
        };
        let name = desc.Description.split(|&c| c == 0).next().unwrap_or_default();
        Card {
            id: [desc.VendorId, desc.DeviceId],
            remote: desc.Flags & DXGI_ADAPTER_FLAG_REMOTE.0 as u32 != 0,
            memory: desc.DedicatedVideoMemory as u64,
            name: String::from_utf16_lossy(name),
        }
    }

    /// Whether it is a graphics chip in this PC. Programs add adapters of their own, for screens that are
    /// none, and those may never open.
    fn is_chip(&self) -> bool {
        // AMD (two), NVIDIA, Intel, Qualcomm.
        !self.remote && matches!(self.id[0], 0x1002 | 0x1022 | 0x10de | 0x8086 | 0x5143)
    }

    /// Whether it has to open too, listed behind `taken`: it was played on last, or `taken` is the processor's
    /// graphics and this one is not. Windows need not have a card that hangs in front.
    fn comes_before(&self, taken: &Card, played: Option<[u32; 2]>) -> bool {
        let small = taken.memory < 1 << 30 && self.memory > 4 * taken.memory;
        self.id != taken.id && (small || (played == Some(self.id) && played != Some(taken.id)))
    }

    /// What it is that it does not open for `why`: `None` if that is no fault of the card's.
    fn silent(&self, why: &Error) -> Option<Silent> {
        if !self.is_chip() || is_reason(why.code()) {
            return None;
        }
        tracing::error!(
            adapter = %self.name,
            code = format_args!("{:#010x}", why.code().0),
            error = %why,
            "host device: the graphics card does not answer, and no other is taken for it ({SWITCH} names one by hand)"
        );
        Some(Silent { name: self.name.clone(), code: why.code() })
    }
}

/// `JAXE_SMOKE_SHUT_CARD=1` in a bench build: the first card in the list does not open, as after a hang, to
/// see what the player gets.
pub(super) fn lets_open(place: usize) -> Result<(), Error> {
    #[cfg(any(test, feature = "bench"))]
    if place == 0 && std::env::var("JAXE_SMOKE_SHUT_CARD").is_ok_and(|v| v == "1") {
        return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
    }
    let _ = place;
    Ok(())
}

/// How a card answered.
pub(super) enum Opened<T> {
    /// Fit for the engine.
    Fit(T),
    /// Fit with the barriers of old: for where no other card is fit.
    Old(T),
    /// It opened and is not fit: it lacks something, or failed at the first try of it.
    Unfit(Error),
    /// It did not open.
    Shut(Error),
    /// It is none, but a program that draws: what to say where nothing else is there.
    Program(fn() -> Error),
}

/// Whether `code`, for which a card did not open, says something other than that it does not answer: it
/// is too old, or Windows' own part does not fit the engine's (also what D3D12 itself has to say, 0x887Exxxx).
fn is_reason(code: HRESULT) -> bool {
    const E_NOTIMPL: u32 = 0x8000_4001;
    const E_NOINTERFACE: u32 = 0x8000_4002;
    const E_INVALIDARG: u32 = 0x8007_0057;
    let word = code.0 as u32;
    code == DXGI_ERROR_UNSUPPORTED
        || matches!(word, E_NOTIMPL | E_NOINTERFACE | E_INVALIDARG)
        || word >> 16 == 0x887e
}

/// Goes through `cards` with `open`, which is given a place in them: the place and `T` of the card to play on, if
/// one is fit, and else why the last one is not.
///
/// `asked`: the name asked for by hand ([`asked`]). `played`: the card played on last, if that is known.
pub(super) fn choose<T>(
    cards: &[Card],
    asked: Option<&str>,
    played: Option<[u32; 2]>,
    mut open: impl FnMut(usize) -> Opened<T>,
) -> Result<(Option<(usize, T)>, Option<Error>), Silent> {
    let (mut old, mut last) = (None, None);
    // Whether a card opened. What is wrong with the ones behind it is then not why it is not played on.
    let mut answered = false;
    for (place, card) in cards.iter().enumerate() {
        if asked.is_some_and(|asked| !is_asked(asked, &card.name)) {
            continue;
        }
        match open(place) {
            Opened::Fit(made) => {
                for (behind, other) in cards.iter().enumerate().skip(place + 1) {
                    if asked.is_none()
                        && other.comes_before(card, played)
                        && let Opened::Unfit(why) | Opened::Shut(why) = open(behind)
                        && let Some(silent) = other.silent(&why)
                    {
                        return Err(silent);
                    }
                }
                return Ok((Some((place, made)), None));
            }
            Opened::Old(made) => {
                answered = true;
                old.get_or_insert((place, made));
            }
            Opened::Program(why) => {
                last.get_or_insert_with(why);
            }
            Opened::Unfit(why) if is_reason(why.code()) => {
                answered = true;
                last = Some(why);
            }
            Opened::Unfit(why) | Opened::Shut(why) => {
                if !answered && let Some(silent) = card.silent(&why) {
                    return Err(silent);
                }
                last = Some(why);
            }
        }
    }
    Ok((old, last))
}

/// The name asked for by hand, in small letters, if a card in the list has it.
pub(super) fn asked<'a>(names: impl Iterator<Item = &'a str>) -> Option<String> {
    asked_as(std::env::var(SWITCH).ok().as_deref(), names)
}

fn asked_as<'a>(value: Option<&str>, mut names: impl Iterator<Item = &'a str>) -> Option<String> {
    let asked = value?.trim().to_lowercase();
    if asked.is_empty() {
        return None;
    }
    if !names.any(|name| is_asked(&asked, name)) {
        tracing::warn!(asked, "host device: no graphics card has this in its name, the choice is as without it ({SWITCH})");
        return None;
    }
    tracing::info!(asked, "host device: only cards with this in their name are tried ({SWITCH})");
    Some(asked)
}

pub(super) fn is_asked(asked: &str, name: &str) -> bool {
    name.to_lowercase().contains(asked)
}

const SILENT: [&str; 2] = ["Your graphics card (", ") does not answer. Restart your PC, then start BUNT again."];

/// A card that is there and does not open.
pub(super) struct Silent {
    name: String,
    code: HRESULT,
}

/// The one of this run, for the words to its error. (An error with words of its own ends the process under Wine.)
static CARD: OnceLock<Silent> = OnceLock::new();

impl Silent {
    /// What the player is told, and the error's number. The launcher reads the line (`reports/diagnosis.rs`).
    fn text(&self) -> String {
        format!("{}{}{} (0x{:08X})", SILENT[0], self.name, SILENT[1], self.code.0)
    }
}

impl From<Silent> for Error {
    fn from(silent: Silent) -> Error {
        let code = silent.code;
        let _ = CARD.set(silent);
        code.into()
    }
}

/// What to say of `error`, if it is that the card does not answer.
pub(crate) fn told(error: &Error) -> Option<String> {
    CARD.get().filter(|silent| silent.code == error.code()).map(Silent::text)
}

/// Whether what [`super::host_result`] says is that the card does not answer.
pub(super) fn is_silent(text: &str) -> bool {
    for_box(text).is_some()
}

/// Shows the player that the card does not answer, where `text` ([`super::require_gameplay_device`]) says so.
/// Only where the engine was started by itself: its console closes with it. What starts it and keeps its words
/// (the launcher, a script) shows them too, and a box would hold up a run that nobody sits at.
pub fn show_silent_card(text: &str) {
    use std::io::IsTerminal as _;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};
    use windows::core::{HSTRING, w};
    let Some(text) = for_box(text).filter(|_| std::io::stderr().is_terminal()) else { return };
    // SAFETY: two strings that outlive the call, and no window to belong to.
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("BUNT"), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
}

/// `text` without its number, if it says that the card does not answer.
fn for_box(text: &str) -> Option<&str> {
    let end = text.find(SILENT[1])? + SILENT[1].len();
    text.starts_with(SILENT[0]).then(|| &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_MEMORY: u32 = 0x8007_000e;
    const REMOVED: u32 = 0x887a_0005;
    const TOO_OLD: u32 = 0x887a_0004;

    fn card(vendor: u32, name: &str) -> Card {
        let device = name.bytes().map(u32::from).sum();
        let mut desc = DXGI_ADAPTER_DESC1 { VendorId: vendor, DeviceId: device, ..Default::default() };
        for (to, from) in desc.Description.iter_mut().zip(name.encode_utf16()) {
            *to = from;
        }
        Card::of(Some(&desc), 1)
    }

    fn radeon() -> Card {
        Card { memory: 16 << 30, ..card(0x1002, "AMD Radeon RX 9070 XT") }
    }

    fn small() -> Card {
        Card { memory: 485 << 20, ..card(0x1002, "AMD Radeon(TM) Graphics") }
    }

    fn shut(code: u32) -> Opened<&'static str> {
        Opened::Shut(Error::from_hresult(HRESULT(code as i32)))
    }

    /// As for a card without the barriers that the engine needs.
    fn lacks() -> Opened<&'static str> {
        Opened::Unfit(DXGI_ERROR_UNSUPPORTED.into())
    }

    /// What `list` comes to: the device's name, or what is told. `None`: no card is fit.
    fn choose<const N: usize>(list: [(Card, Opened<&'static str>); N]) -> Option<Result<&'static str, String>> {
        choose_as(list, None, None)
    }

    fn choose_as<const N: usize>(
        list: [(Card, Opened<&'static str>); N],
        asked: Option<&str>,
        played: Option<&Card>,
    ) -> Option<Result<&'static str, String>> {
        let (cards, opened): (Vec<_>, Vec<_>) = list.into_iter().map(|(card, opened)| (card, Some(opened))).unzip();
        let mut opened = opened;
        let open = |place: usize| opened[place].take().expect("no card is opened twice");
        match super::choose(&cards, asked, played.map(|card| card.id), open) {
            Ok((chosen, _)) => chosen.map(|(_, made)| Ok(made)),
            Err(silent) => Some(Err(silent.text())),
        }
    }

    #[test]
    fn a_card_that_does_not_open_is_not_replaced_by_the_small_one() {
        for code in [NO_MEMORY, 0x8007_0008, REMOVED, 0x887a_0006, 0x887a_0020, 0x8000_4005] {
            let told = format!(
                "Your graphics card (AMD Radeon RX 9070 XT) does not answer. Restart your PC, then start BUNT again. (0x{code:08X})"
            );
            assert_eq!(choose([(radeon(), shut(code)), (small(), Opened::Fit("small"))]), Some(Err(told.clone())));
            // It is the only one, or others are in front that are none or that no driver of today opens.
            assert_eq!(choose([(radeon(), shut(code))]), Some(Err(told.clone())));
            // It opens, and then makes nothing.
            let stuck = Opened::Unfit(Error::from_hresult(HRESULT(code as i32)));
            assert_eq!(choose([(radeon(), stuck), (small(), Opened::Fit("small"))]), Some(Err(told.clone())));
            let screen = card(0x1414, "A screen that is none");
            let old = card(0x10de, "NVIDIA GeForce GT 710");
            let small = (small(), Opened::Fit("small"));
            assert_eq!(choose([(screen, shut(NO_MEMORY)), (old, shut(TOO_OLD)), (radeon(), shut(code)), small]), Some(Err(told)));
        }
    }

    #[test]
    fn every_other_pc_starts_as_before() {
        let fit = |card| (card, Opened::Fit("this"));
        // One card, two cards, the card taken out.
        assert_eq!(choose([fit(small())]), Some(Ok("this")));
        assert_eq!(choose([fit(radeon()), (small(), shut(NO_MEMORY))]), Some(Ok("this")));
        // A card that is too old or has an old driver, before processor graphics that are fit (#852).
        assert_eq!(choose([(card(0x10de, "GTX 960M"), lacks()), fit(small())]), Some(Ok("this")));
        for code in [TOO_OLD, 0x8007_0057, 0x8000_4002, 0x887e_0003] {
            assert_eq!(choose([(radeon(), shut(code)), fit(small())]), Some(Ok("this")), "{code:#x}");
        }
        // What is no graphics chip, or says nothing of itself.
        let nobody = Card::of(None, 2);
        assert_eq!(nobody.name, "adapter #2");
        let remote = Card { remote: true, ..radeon() };
        for other in [card(0x1414, "Remote Display Adapter"), nobody, remote] {
            assert_eq!(choose([(other, shut(NO_MEMORY)), fit(radeon())]), Some(Ok("this")));
        }
        // A card held for where no other is fit: the one behind it does not matter.
        assert_eq!(choose([(radeon(), Opened::Old("old")), (small(), shut(NO_MEMORY))]), Some(Ok("old")));
        assert_eq!(choose([(radeon(), Opened::Old("old")), fit(small())]), Some(Ok("this")));
        // No card is fit, and the better one said why.
        assert_eq!(choose([(radeon(), lacks()), (small(), shut(NO_MEMORY))]), None);
    }

    #[test]
    #[ignore = "a graphics card on Windows, JAXE_SMOKE_SHUT_CARD=1, no rendering"]
    fn the_host_device_is_not_made_on_the_next_card() {
        // SAFETY: as in the making of the host: no queue, no work.
        let error = unsafe { super::super::select_host_device() }.map(drop).unwrap_err();
        let told = told(&error).unwrap();
        assert!(is_silent(&told) && told.ends_with(" (0x8007000E)"), "{told}");
    }

    #[test]
    fn a_name_by_hand_counts_where_a_card_has_it() {
        let names = ["AMD Radeon RX 9070 XT", "AMD Radeon(TM) Graphics"];
        let asked = |value| asked_as(value, names.into_iter());
        for nothing in [None, Some(""), Some("  "), Some("RTX 5090")] {
            assert_eq!(asked(nothing), None, "{nothing:?}");
        }
        let only = asked(Some(" radeon(tm) ")).unwrap();
        assert_eq!(names.map(|name| is_asked(&only, name)), [false, true]);
        let both = asked(Some("Radeon")).unwrap();
        assert_eq!(names.map(|name| is_asked(&both, name)), [true, true]);

        // The small one asked for, while the card does not answer and was played on last.
        let list = || [(radeon(), shut(NO_MEMORY)), (small(), Opened::Fit("small"))];
        assert_eq!(choose_as(list(), Some(&only), Some(&radeon())), Some(Ok("small")));
        let other_way = [(small(), Opened::Fit("small")), (radeon(), shut(NO_MEMORY))];
        assert_eq!(choose_as(other_way, Some(&only), Some(&radeon())), Some(Ok("small")));
        assert!(matches!(choose_as(list(), None, Some(&small())), Some(Err(_))));
        // The card asked for, which does not answer.
        assert!(matches!(choose_as(list(), asked(Some("9070")).as_deref(), None), Some(Err(_))));
    }

    #[test]
    fn a_card_that_hangs_need_not_be_in_front_in_the_list() {
        let list = |taken: &Card, last| [(taken.clone(), Opened::Fit("taken")), (radeon(), last)];
        let stops = |taken: &Card, played: Option<&Card>| match choose_as(list(taken, shut(NO_MEMORY)), None, played) {
            Some(Err(told)) => told.starts_with("Your graphics card (AMD Radeon RX 9070 XT) does not"),
            other => other != Some(Ok("taken")),
        };
        // The processor's graphics do not stand in for a card, whatever was played on.
        let gone = card(0x10de, "gone");
        for played in [None, Some(&small()), Some(&radeon()), Some(&gone)] {
            assert!(stops(&small(), played), "{played:?}");
        }
        // Between two cards it goes by which was played on last.
        let other = Card { memory: 8 << 30, ..card(0x10de, "NVIDIA GeForce RTX 4070") };
        assert!(stops(&other, Some(&radeon())));
        for played in [None, Some(&other), Some(&gone)] {
            assert!(!stops(&other, played), "{played:?}");
        }
        // It opens, or is too old by now.
        for last in [Opened::Fit("card"), Opened::Old("card"), shut(TOO_OLD), lacks()] {
            assert_eq!(choose_as(list(&small(), last), None, Some(&radeon())), Some(Ok("taken")));
        }
        // A small one behind a card is not asked at all.
        let mut asked = vec![];
        let open = |place| {
            asked.push(place);
            Opened::Fit(())
        };
        assert!(super::choose(&[radeon(), small()], None, Some(radeon().id), open).is_ok());
        assert_eq!(asked, [0]);
    }

    #[test]
    fn the_box_has_the_words_alone_and_only_for_this() {
        let silent = Silent { name: "RX (9070)".to_owned(), code: HRESULT(NO_MEMORY as i32) };
        let told = silent.text();
        let words = "Your graphics card (RX (9070)) does not answer. Restart your PC, then start BUNT again.";
        assert_eq!(told, format!("{words} (0x8007000E)"));
        assert_eq!(for_box(&told), Some(words));
        for other in ["Jaxe could not initialize Direct3D 12 (0x8007000E).", "", ") does not answer."] {
            assert_eq!(for_box(other), None, "{other}");
        }
    }
}
