//! `JAXE_INDIRECT_PARTS=<words>`, in every build: what [`super::guard`] does ahead of an indirect
//! call, one thing at a time. A test for a fault that the guard hides and that is none of what it
//! looks for. Off unless asked for, and no mend: nothing is left out by `wait` and `state`.
//!
//! The words are joined with commas, blanks or plus signs. Which calls: `dispatch`, `draw` (with
//! indices or without), `mesh`, `windows` (the draws by the two vertex programs of distant windows
//! alone); all but for the last where none is named. What is put ahead of them:
//!
//! - `wait`: a global barrier, compute's unordered access to indirect arguments, compute shading to
//!   execute-indirect. Nothing else: the call reads the title's own record, and what the list has
//!   set stays. (The guard's stands behind its look and ahead of the call, at this very place.)
//! - `state`: our compute root signature and pipeline are set, and the title's pipeline, its depth
//!   bias and, for a dispatch, its root signature and all its roots again.
//! - `look`: the guard's whole work, so `state`, its dispatch and `wait`, but the call reads the
//!   title's own record and not the copy.
//! - `copy`: as `look`, and the call reads the copy. This is the guard.
//!
//! What is not told apart: behind a dispatch of ours the draws with one window program have a barrier
//! of the layer's each, not one a run (`crate::draw::window_order`), so `look` and `copy` have more
//! waits than `wait`. `JAXE_WINDOW_BARRIER=each` has that alone.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

use super::{MESH, guard};
use crate::barriers::{Wait, wait};
use crate::host::HostList;

/// What is put ahead of a call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Ahead {
    wait: bool,
    state: bool,
    look: bool,
    copy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Dispatch,
    Draw,
    Mesh,
    Windows,
}
const KINDS: [(&str, Kind); 4] =
    [("dispatch", Kind::Dispatch), ("draw", Kind::Draw), ("mesh", Kind::Mesh), ("windows", Kind::Windows)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    /// As [`KINDS`].
    kinds: [bool; 4],
    ahead: Ahead,
}

impl Asked {
    /// None where nothing is to be put ahead of anything; `Err` with a word that is not known.
    fn of(value: &str) -> Result<Option<Self>, &str> {
        let (mut kinds, mut ahead) = ([false; 4], Ahead::default());
        for word in value.split([',', '+', ' ']).filter(|w| !w.is_empty()) {
            match word {
                "wait" => ahead.wait = true,
                "state" => ahead.state = true,
                "look" => ahead.look = true,
                "copy" => ahead.copy = true,
                _ => match KINDS.iter().position(|(name, _)| *name == word) {
                    Some(at) => kinds[at] = true,
                    None => return Err(word),
                },
            }
        }
        if kinds == [false; 4] {
            kinds = [true, true, true, false];
        }
        Ok((ahead != Ahead::default()).then_some(Self { kinds, ahead }))
    }

    fn takes(&self, kind: u32, program: &str) -> Option<Kind> {
        let kind_of = match kind {
            0 | 1 => Kind::Draw,
            2 => Kind::Dispatch,
            MESH => Kind::Mesh,
            _ => return None,
        };
        let windows = kind_of == Kind::Draw && matches!(program, "81749e9de9a48b7b" | "5661fc67ffeefd94");
        let has = |kind: Kind| self.kinds[kind as usize];
        if windows && has(Kind::Windows) { Some(Kind::Windows) } else { has(kind_of).then_some(kind_of) }
    }
}

fn asked() -> Option<Asked> {
    static ASKED: OnceLock<Option<Asked>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let value = std::env::var("JAXE_INDIRECT_PARTS").ok()?;
        let asked = Asked::of(&value.to_ascii_lowercase()).unwrap_or_else(|word| {
            tracing::warn!("indirect parts: {word} is no word of JAXE_INDIRECT_PARTS, which has no effect");
            None
        })?;
        let kinds: Vec<_> = KINDS.iter().filter(|(_, k)| asked.kinds[*k as usize]).map(|(name, _)| *name).collect();
        tracing::info!(?kinds, ahead = ?asked.ahead, "indirect parts: put ahead of indirect calls (JAXE_INDIRECT_PARTS)");
        Some(asked)
    })
}

/// The calls by kind, and by kind those with a wait of ours, our state set and a look ahead of them.
static CALLS: [[AtomicU64; 4]; 4] = [const { [const { AtomicU64::new(0) }; 4] }; 4];

/// What the call reads, and what is left for the caller.
pub(crate) struct Put {
    /// The copy the call reads, where it does not read the title's own record.
    pub(crate) copy: Option<(ID3D12Resource, u64)>,
    /// The list's compute root signature and pipeline are ours.
    pub(crate) state: bool,
}

/// Puts what is asked for ahead of an indirect call that comes next in `list`. None: nothing is.
pub(crate) fn ahead(
    list: &HostList,
    own: (&ID3D12Resource, u64),
    call: (u32, u32, u32),
    count: Option<(&ID3D12Resource, u64)>,
    program: &str,
) -> Option<Put> {
    let asked = asked()?;
    let kind = asked.takes(call.0, program)?;
    Some(put(list, asked.ahead, kind, own, call, count, program))
}

fn put(
    list: &HostList,
    ahead: Ahead,
    kind: Kind,
    own: (&ID3D12Resource, u64),
    call: (u32, u32, u32),
    count: Option<(&ID3D12Resource, u64)>,
    program: &str,
) -> Put {
    let note = |what: usize| CALLS[what][kind as usize].fetch_add(1, Relaxed);
    note(0);
    if ahead.look || ahead.copy {
        let copy = guard::checked(list, own, call, count, program);
        let state = copy.is_some();
        if state {
            (1..4).for_each(|what| _ = note(what));
        }
        return Put { copy: copy.filter(|_| ahead.copy), state };
    }
    let state = ahead.state && guard::bind(list);
    if state {
        note(2);
    }
    if ahead.wait {
        // (It orders more and nothing less, so the barrier ahead of a run of windows still stands.)
        list.window_order.through(|| wait(list, Wait::ClampAfter));
        note(1);
    }
    Put { copy: None, state }
}

/// At the end of a run, which the loss of the card is too.
pub(crate) fn say_at_the_end() {
    if asked().is_some() {
        tracing::info!("{}", line(CALLS.each_ref().map(|of| of.each_ref().map(|n| n.load(Relaxed)))));
    }
}

fn line([calls, waits, states, looks]: [[u64; 4]; 4]) -> String {
    let by_kind = |of: [u64; 4]| {
        let each: Vec<_> = KINDS.iter().map(|(name, kind)| format!("{name} {}", of[*kind as usize])).collect();
        each.join(", ")
    };
    format!(
        "indirect parts, by the end of the run: calls: {}; waits of ours ahead of them: {}; state set anew: {}; looks: {}",
        by_kind(calls),
        by_kind(waits),
        by_kind(states),
        by_kind(looks)
    )
}

#[cfg(test)]
mod tests;
