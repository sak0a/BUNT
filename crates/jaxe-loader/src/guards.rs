//! Guards for faults in the title's own code (build 1.0.2.1).
//!
//! Each guard is about one place where the title stops, hangs or damages
//! memory by itself. It compares all the code it relies on with the code it
//! was written for before anything is changed. With another build, or one
//! byte that differs, the title stays as it is and one line of the log says
//! so. A guard acts only where the title would otherwise go wrong. Each has a
//! switch of its own, but for those of [`RARE_FAULTS`], which share one. `0`,
//! `off`, `false` or `no` leaves it out.
//! Trial guards require an explicit `1`, `on`, `true` or `yes`, or a word of
//! their own.

mod ambient_entry;
mod audio_lock;
mod batch_contexts;
mod detail_points;
mod first_level;
mod frame_pools;
mod gone_children;
mod gone_effects;
mod gone_junctions;
mod gone_parts;
mod leg_ik;
mod missing_parts;
mod object_list;
mod packed_vectors;
mod phase_ring;
mod pools;
mod queue_turns;
mod record_set;
mod reset_pass;
mod script_list;
mod script_reads;
mod shadow_group;
mod stale_job;
#[cfg(all(test, windows))]
mod testing;
mod uploads;
mod wheel_contacts;

use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction};
use std::ops::Range;
use windows_sys::Win32::Foundation::{
    EXCEPTION_ACCESS_VIOLATION, EXCEPTION_BREAKPOINT, GetLastError, SetLastError,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_POINTERS, EXCEPTION_RECORD,
};

/// BLAKE3 of build 1.0.2.1's image, the only build the offsets describe.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// The one switch of the guards for faults that few players meet.
const RARE_FAULTS: &str = "JAXE_RARE_FAULT_GUARD";

/// The title's image as it is mapped.
#[derive(Clone, Copy)]
struct Image {
    base: usize,
    size: usize,
}

impl Image {
    /// The address of the `len` bytes at `rva`, if all are in the image.
    fn at(self, rva: usize, len: usize) -> Option<usize> {
        (rva.checked_add(len)? <= self.size).then(|| self.base + rva)
    }

    /// The `len` bytes of code at `rva`.
    fn code(self, rva: usize, len: usize) -> Option<&'static [u8]> {
        let at = self.at(rva, len)?;
        // SAFETY: inside the image, which stays mapped ([`install_guards`]).
        Some(unsafe { std::slice::from_raw_parts(at as *const u8, len) })
    }

    /// Whether each place holds the code it was read with.
    fn holds(self, sites: &[(usize, &[u8])]) -> Result<(), String> {
        for &(rva, code) in sites {
            if self.code(rva, code.len()) != Some(code) {
                return Err(format!(
                    "the code at title+{rva:#x} is not the code expected"
                ));
            }
        }
        Ok(())
    }
}

/// Instructions of the title's code, read one after another.
impl Image {
    fn instructions(
        self,
        place: Range<usize>,
    ) -> Result<impl Iterator<Item = Instruction>, String> {
        let code = self
            .code(place.start, place.len())
            .ok_or("the code is outside the image")?;
        let ip = place.start as u64;
        Ok(Decoder::with_ip(64, code, ip, DecoderOptions::NONE).into_iter())
    }

    /// Whether the code read from `from` on has an instruction that starts at
    /// `to`.
    fn reads_on(self, from: usize, to: usize) -> Result<(), String> {
        let ends = self
            .instructions(from..to)?
            .last()
            .map(|last| (last.next_ip(), last.is_invalid()));
        if ends != Some((to as u64, false)) {
            return Err(format!("no instruction starts at title+{to:#x}"));
        }
        Ok(())
    }

    /// Whether no direct jump of the code in `around` goes into `place`,
    /// except to its start.
    fn no_jump_into(self, place: Range<usize>, around: Range<usize>) -> Result<(), String> {
        let inside = place.start as u64 + 1..place.end as u64;
        let jumps = |i: &Instruction| {
            matches!(
                i.flow_control(),
                FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch
            ) && inside.contains(&i.near_branch_target())
        };
        match self.instructions(around)?.find(jumps) {
            Some(jump) => Err(format!("title+{:#x} jumps into the place", jump.ip())),
            None => Ok(()),
        }
    }
}

/// One guard: its switch, what it does, and what puts it in.
struct Guard {
    switch: &'static str,
    does: &'static str,
    /// Call before the title runs, on an image of [`BUILD`].
    install: unsafe fn(Image) -> Result<(), String>,
}

const GUARDS: [Guard; 24] = [
    Guard {
        switch: frame_pools::SWITCH,
        does: "a thread that asks a frame pool for memory before it is set up waits for it",
        install: frame_pools::install,
    },
    Guard {
        switch: batch_contexts::SWITCH,
        does: "a batch of frame jobs that finds no context free waits for one",
        install: batch_contexts::install,
    },
    Guard {
        switch: phase_ring::SWITCH,
        does: "an entry for the full ring of recording jobs waits for room",
        install: phase_ring::install,
    },
    Guard {
        switch: detail_points::SWITCH,
        does: "a vehicle's list of detail points stays as short as its reader has room for",
        install: detail_points::install,
    },
    Guard {
        switch: ambient_entry::SWITCH,
        does: "an entry of what stands around counts as there once it is made",
        install: ambient_entry::install,
    },
    Guard {
        switch: leg_ik::SWITCH,
        does: "a character whose shape is gone has its legs set as if the shape had no height",
        install: leg_ik::install,
    },
    Guard {
        switch: script_list::SWITCH,
        does: "a script that reads an entry of a list that is not there gets the answer for an empty one",
        install: script_list::install,
    },
    Guard {
        switch: missing_parts::SWITCH,
        does: "a question about a part that is not there gets the answer for an empty one",
        install: missing_parts::install,
    },
    Guard {
        switch: object_list::SWITCH,
        does: "a frame's list of objects takes no more than it has room for",
        install: object_list::install,
    },
    Guard {
        switch: record_set::SWITCH,
        does: "a full set of records loses its oldest before it grows past what it can count",
        install: record_set::install,
    },
    Guard {
        switch: gone_children::SWITCH,
        does: "a child of an object that is gone is passed over",
        install: gone_children::install,
    },
    Guard {
        switch: stale_job::SWITCH,
        does: "a job about an object that is gone counts as done",
        install: stale_job::install,
    },
    Guard {
        switch: audio_lock::SWITCH,
        does: "a mixer without an output gives its lock back",
        install: audio_lock::install,
    },
    Guard {
        switch: first_level::SWITCH,
        does: "a texture's first level has nothing taken off for one in front of it",
        install: first_level::install,
    },
    Guard {
        switch: gone_parts::SWITCH,
        does: "a part of an object that is gone is passed over",
        install: gone_parts::install,
    },
    Guard {
        switch: gone_junctions::SWITCH,
        does: "a vehicle whose road junction is gone drives on without it",
        install: gone_junctions::install,
    },
    Guard {
        switch: wheel_contacts::SWITCH,
        does: "what a vehicle's wheels touch is let go of once",
        install: wheel_contacts::install,
    },
    Guard {
        switch: packed_vectors::SWITCH,
        does: "a record's vector is copied wherever it starts",
        install: packed_vectors::install,
    },
    Guard {
        switch: shadow_group::SWITCH,
        does: "the sun's shadows are drawn with the shaders there are, not with those a reset gave back",
        install: shadow_group::install,
    },
    Guard {
        switch: reset_pass::SWITCH,
        does: "a reset passes over a pass whose target or effect is not there",
        install: reset_pass::install,
    },
    Guard {
        switch: gone_effects::SWITCH,
        does: "a sound effect that is gone is passed over by its mixer",
        install: gone_effects::install,
    },
    Guard {
        switch: pools::models::SWITCH,
        does: "the title unloads before its models have no place left",
        install: pools::models::install,
    },
    Guard {
        switch: pools::objects::SWITCH,
        does: "an object of the world goes without a record when there is none left",
        install: pools::objects::install,
    },
    Guard {
        switch: pools::counts::SWITCH,
        does: "the log says how full the title's pools are",
        install: pools::counts::install,
    },
];

const TRIALS: &[Guard] = &[
    Guard {
        switch: uploads::SWITCH,
        does: "an upload job stops when it removes the last queue from its list",
        install: uploads::install,
    },
    Guard {
        switch: queue_turns::SWITCH,
        does: "a producer waiting to publish a queue entry yields to earlier producers",
        install: queue_turns::install,
    },
    Guard {
        switch: script_reads::SWITCH,
        does: "a mission's script lets go of an object that was never made (all: a script's read through nothing gives 0)",
        install: script_reads::install,
    },
    Guard {
        switch: pools::room::SWITCH,
        does: "three of the title's pools have more places",
        install: pools::room::install,
    },
];

/// Whether a guard's switch asks for the title's own code.
fn off(word: Option<&str>) -> bool {
    word.is_some_and(|word| {
        ["0", "off", "false", "no"]
            .iter()
            .any(|off| word.trim().eq_ignore_ascii_case(off))
    })
}

fn selected(value: impl Fn(&str) -> Option<String>) -> impl Iterator<Item = &'static Guard> {
    GUARDS
        .iter()
        .map(|g| (g, true))
        .chain(TRIALS.iter().map(|g| (g, false)))
        .filter_map(move |(guard, default_on)| {
            let Guard { switch, does, .. } = guard;
            let word = value(switch);
            if off(word.as_deref()) {
                tracing::info!("guard: left out ({switch}=0): {does}");
                return None;
            }
            let asked = word.is_some_and(|word| {
                ["1", "on", "true", "yes", script_reads::ALL]
                    .iter()
                    .any(|v| word.trim().eq_ignore_ascii_case(v))
            });
            (default_on || asked).then_some(guard)
        })
}

/// Puts the guards in the image at `base`, whose original BLAKE3 is
/// `blake3_hex`, and says for each whether it is in.
///
/// # Safety
/// The whole image (`size` bytes) is mapped at `base` and stays so, and no
/// thread runs its code yet.
pub unsafe fn install_guards(blake3_hex: &str, base: usize, size: usize) {
    if blake3_hex != BUILD {
        tracing::info!("guard: none for this build of the title");
        return;
    }
    for guard in selected(|name| std::env::var(name).ok()) {
        let Guard { switch, does, .. } = guard;
        // SAFETY: the build the guards are for, before it runs.
        match unsafe { (guard.install)(Image { base, size }) } {
            Ok(()) => tracing::info!("guard: {does} ({switch})"),
            Err(why) => tracing::warn!("guard: left out, {why}: {does} ({switch})"),
        }
    }
}

/// The bytes [`make_room`] takes near the image, in whole pages.
pub(crate) const ROOM: usize = object_list::ARRAY.span().next_multiple_of(4096);

/// Gives what the title has too little room for a larger place, in the image
/// at `base`, whose original BLAKE3 is `blake3_hex`.
///
/// # Safety
/// As [`install_guards`]. No hook or guard is in the image yet either: a copy
/// of an instruction in one would keep the old address.
pub unsafe fn make_room(blake3_hex: &str, base: usize, size: usize) {
    const DOES: &str = "a frame's list of objects";
    let switch = object_list::ROOM_SWITCH;
    if blake3_hex != BUILD {
        return;
    }
    if off(std::env::var(switch).ok().as_deref()) {
        tracing::info!("guard: {DOES} has the title's own room ({switch}=0)");
        return;
    }
    // SAFETY: by contract, on the build it is for.
    match unsafe { object_list::make_room(Image { base, size }) } {
        Ok(records) => tracing::info!("guard: {DOES} has room for {records} ({switch})"),
        Err(why) => tracing::warn!("guard: {DOES} has the title's own room, {why} ({switch})"),
    }
}

/// Where the list of the objects a frame sees is, if [`make_room`] has moved
/// it: its first record's address, and how many records it has room for.
pub fn moved_object_list() -> Option<(usize, usize)> {
    object_list::moved()
}

/// For the vectored handler, before an exception is reported: whether it is
/// one a guard knows, and the thread goes on where the guard says.
///
/// # Safety
/// `info` is the exception being dispatched on this thread, with a record and
/// a context.
pub(crate) unsafe fn answered(info: *mut EXCEPTION_POINTERS) -> bool {
    // SAFETY: by contract.
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    // SAFETY: this thread's last error, which the title's code goes on with.
    let error = unsafe { GetLastError() };
    let answered = match record.ExceptionCode {
        EXCEPTION_BREAKPOINT => {
            frame_pools::waited(record, context)
                || batch_contexts::waited(record, context)
                || pools::objects::answered(record, context)
        }
        EXCEPTION_ACCESS_VIOLATION => {
            leg_ik::answered(record, context)
                || script_list::answered(record, context)
                || missing_parts::answered(record, context)
                || gone_children::answered(record, context)
                || gone_parts::answered(record, context)
                || gone_junctions::answered(record, context)
                || gone_effects::answered(record, context)
                || script_reads::answered(record, context)
        }
        _ => false,
    };
    // SAFETY: as above.
    unsafe { SetLastError(error) };
    answered
}

pub(crate) use pools::counts::at_a_crash as pools_at_a_crash;
pub use pools::counts::say as say_pools;
pub(crate) use script_reads::answered_before;

/// Whether the thread is at the title's `int3` at `stop`. Windows reports the
/// `int3` itself, others the byte behind it.
fn stopped_at(stop: usize, record: &EXCEPTION_RECORD, context: &CONTEXT) -> bool {
    let at = |at: usize| at == stop || at == stop + 1;
    record.ExceptionCode == EXCEPTION_BREAKPOINT
        && record.ExceptionFlags == 0
        && at(record.ExceptionAddress as usize)
        && at(context.Rip as usize)
}

/// Whether the instruction at `at` read from `address`, where nothing is.
fn read_nothing(at: usize, address: usize, record: &EXCEPTION_RECORD, context: &CONTEXT) -> bool {
    record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION
        && record.ExceptionFlags == 0
        && record.NumberParameters >= 2
        && record.ExceptionInformation[..2] == [0, address]
        && record.ExceptionAddress as usize == at
        && context.Rip as usize == at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guard_is_in_unless_its_switch_says_off() {
        for word in ["0", "off", "OFF", " false ", "no"] {
            assert!(off(Some(word)), "{word:?}");
        }
        for word in [None, Some(""), Some("1"), Some("on"), Some("yes")] {
            assert!(!off(word), "{word:?}");
        }
    }

    #[test]
    fn code_is_compared_only_inside_the_image() {
        let bytes: &'static [u8; 4] = &[1, 2, 3, 4];
        let image = Image {
            base: bytes.as_ptr() as usize,
            size: bytes.len(),
        };
        assert!(image.holds(&[(0, &[1, 2]), (2, &[3, 4])]).is_ok());
        let other = image.holds(&[(0, &[1, 2]), (2, &[3, 5])]).unwrap_err();
        assert!(other.contains("title+0x2 "), "{other}");
        assert!(image.holds(&[(3, &[4, 0])]).is_err(), "past the end");
        assert!(image.holds(&[(usize::MAX, &[4])]).is_err());
    }

    #[test]
    fn another_build_is_not_touched() {
        // SAFETY: an image of another build is neither read nor written.
        unsafe { install_guards("0000", 0, usize::MAX) };
    }
}
