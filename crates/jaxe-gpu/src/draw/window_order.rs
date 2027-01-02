//! One barrier ahead of a run of distant window draws, not one ahead of each.
//!
//! The program that draws distant windows reads what compute wrote, and some Radeons draw it
//! before that is there: each such draw had a barrier of the layer's ahead of it
//! (`crate::barriers::window_order`: compute's unordered access to every shader's reads and to
//! the arguments). It drains the card, some thirty times a frame in a city.
//!
//! **Why the second one of two says nothing new.** A barrier orders the work before it in its
//! first scope, and what another barrier brought into that scope, ahead of the work after it in
//! its second. Both barriers have the same scopes, so work ahead of the first is ordered by the
//! first alone, before the same later work. Left is what was recorded between the two. It is
//! ordered by the second only if it ran in a compute program, or if a barrier between the two
//! carried it there. So with neither between them the second barrier orders nothing: the card
//! runs the same work in the same order.
//!
//! What stands between two draws of a run is therefore only draws, of programs that store
//! nothing. (A draw that stores is in no scope of this barrier either. It ends the run all the
//! same, so that no order a card kept without being asked to goes.) The list hears of
//! everything else: each command it records is noted ([`HostList::note_gpu_work`]) and so is
//! each barrier of the title's ([`HostList::note_barriers`]), and both end the run, whoever
//! records them: a dispatch, the pass that clamps indirect arguments, a copy, a clear, a
//! structure build, another pass of the layer's. (The clock's marks, `crate::cardzones`, are not
//! noted: they read and write nothing a program does.) A list that is opened begins with no
//! barrier. Lists of a diagnostics build have copies of its own at the draws and keep the
//! barrier of each; so do cards without enhanced barriers, whose buffers change state unnoted.
//!
//! The idea is recompdev's, tequila 5a5a3397, `crates/larp-gpu/src/draw.rs` (GPL-3.0-or-later),
//! which ends a run at dispatches, list cuts and resets, and not at barriers.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::host::HostList;
use crate::pipeline::host::HostPipeline;

/// `JAXE_WINDOW_BARRIER`: `0` leaves the barriers out, `each` has one ahead of each draw; else
/// one ahead of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Barriers {
    None,
    Each,
    Runs,
}

fn chosen(value: Option<&str>, noted: bool) -> Barriers {
    match value.map(str::trim) {
        Some("0") => Barriers::None,
        Some("each") => Barriers::Each,
        _ if noted => Barriers::Runs,
        _ => Barriers::Each,
    }
}

/// Whether the last of these barriers on a list still stands: nothing was recorded since that
/// could give the next one something to order. One thread at a time records a list.
#[derive(Default)]
pub(crate) struct WindowOrder(AtomicBool);

impl WindowOrder {
    /// Something else was recorded, or the list was opened.
    #[inline(always)]
    pub(crate) fn end(&self) {
        if self.0.load(Relaxed) {
            self.0.store(false, Relaxed);
        }
    }

    /// A distant window draw comes: whether it needs a barrier. `begin` after recording it.
    fn needs(&self, barriers: Barriers) -> bool {
        match barriers {
            Barriers::None => false,
            Barriers::Each => true,
            Barriers::Runs => !self.0.load(Relaxed),
        }
    }

    fn begin(&self) {
        self.0.store(true, Relaxed);
    }

    /// A draw is `noted` as any command is; one that stores nothing (`plain`, asked only in a
    /// run) leaves the run as it is.
    #[inline(always)]
    fn draw(&self, plain: impl FnOnce() -> bool, noted: impl FnOnce()) {
        let stands = self.0.load(Relaxed) && plain();
        noted();
        if stands {
            self.begin();
        }
    }
}

/// Ahead of a distant window draw, with everything else it needs recorded.
pub(super) fn before_draw(list: &HostList) {
    static CHOSEN: OnceLock<Barriers> = OnceLock::new();
    let barriers = *CHOSEN.get_or_init(|| {
        let noted = !cfg!(feature = "diagnostics") && !crate::barriers::legacy::enabled();
        let barriers = chosen(std::env::var("JAXE_WINDOW_BARRIER").ok().as_deref(), noted);
        tracing::info!(?barriers, "distant windows: barriers ahead of their draws (JAXE_WINDOW_BARRIER)");
        barriers
    });
    // (Under either answer `window_order` says whether a barrier stands.)
    let barriers = match barriers {
        Barriers::Runs if !crate::turns::on(crate::turns::Feature::WindowBarrier, true) => Barriers::Each,
        other => other,
    };
    if list.window_order.needs(barriers) {
        crate::barriers::window_wait(list);
        list.window_order.begin();
    } else if barriers == Barriers::Runs {
        crate::turns::acted("window-barrier");
        static FIRST: std::sync::Once = std::sync::Once::new();
        FIRST.call_once(|| tracing::info!("distant windows: a draw goes behind the barrier of the one before it"));
    }
}

/// A look at the record of a distant window draw was recorded behind [`before_draw`], with the
/// barrier that shows its copy to that draw: nothing else it did is for a later one, so the barrier
/// ahead of it still stands.
pub(super) fn looked_at_record(list: &HostList) {
    list.window_order.begin();
}

impl HostList {
    /// [`HostList::note_gpu_work`] for a draw of `p` about to be recorded.
    #[inline(always)]
    pub(super) fn note_draw<'a>(&self, p: impl FnOnce() -> Option<&'a HostPipeline>) {
        self.window_order.draw(|| p().is_some_and(plain), || self.note_gpu_work());
    }
}

/// Whether no program of `p` stores anything but its targets.
fn plain(p: &HostPipeline) -> bool {
    !p.compute
        && p.mesh_emu.is_none()
        && p.stages.iter().all(|s| {
            let t = s.translated();
            !t.replaced && !t.stores && !t.stores_images && !t.stores_by_address
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::barriers::{
        ACCESS_COMMON, ACCESS_COPY_DEST, ACCESS_INDIRECT_ARGUMENT, ACCESS_SHADER_RESOURCE,
        ACCESS_UNORDERED_ACCESS, Global, SYNC_ALL, SYNC_ALL_SHADING, SYNC_COMPUTE_SHADING, SYNC_COPY,
        SYNC_EXECUTE_INDIRECT, window_order,
    };

    const PIXEL: u32 = 0x10;
    const VERTEX: u32 = 0x8;
    const TARGET: u32 = 0x40;

    /// What a list records, as the engine tells the list of it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Command {
        /// A distant window draw: reads arguments and what compute wrote.
        Window,
        /// Another draw; one that stores.
        Draw,
        StoringDraw,
        Dispatch,
        Copy,
        /// The title's, or the layer's around its copies and passes.
        Barrier(Global),
        /// The rest goes into another host list.
        Cut,
    }

    const fn global(sync: [u32; 2], access: [u32; 2]) -> Command {
        Command::Barrier(Global { sync, access })
    }

    const COMMANDS: [Command; 11] = {
        use Command::*;
        const UAV: u32 = ACCESS_UNORDERED_ACCESS;
        [
            Window,
            Draw,
            StoringDraw,
            Dispatch,
            Copy,
            Cut,
            global([SYNC_ALL; 2], [ACCESS_COMMON; 2]),
            // Carry a pixel program's stores, and a copy, into compute's scope.
            global([PIXEL, SYNC_COMPUTE_SHADING], [UAV; 2]),
            global([SYNC_COPY, SYNC_COMPUTE_SHADING], [ACCESS_COPY_DEST, UAV]),
            global([SYNC_COMPUTE_SHADING, SYNC_COPY], [UAV, ACCESS_COPY_DEST]),
            global([SYNC_ALL_SHADING, SYNC_ALL_SHADING], [UAV, ACCESS_SHADER_RESOURCE]),
        ]
    };

    /// The accesses of a command: stage, access.
    fn uses(c: Command) -> &'static [(u32, u32)] {
        const READ: (u32, u32) = (PIXEL, ACCESS_SHADER_RESOURCE);
        match c {
            Command::Window => &[(SYNC_EXECUTE_INDIRECT, ACCESS_INDIRECT_ARGUMENT), (VERTEX, ACCESS_SHADER_RESOURCE), READ],
            Command::Draw => &[(VERTEX, ACCESS_SHADER_RESOURCE), READ, (TARGET, 0x8)],
            Command::StoringDraw => &[READ, (PIXEL, ACCESS_UNORDERED_ACCESS)],
            Command::Dispatch => &[(SYNC_COMPUTE_SHADING, ACCESS_SHADER_RESOURCE), (SYNC_COMPUTE_SHADING, ACCESS_UNORDERED_ACCESS)],
            Command::Copy => &[(SYNC_COPY, ACCESS_COPY_DEST)],
            Command::Barrier(_) | Command::Cut => &[],
        }
    }

    /// The single stages a scope covers (of those in this test).
    fn stages(sync: u32) -> u32 {
        const ALL: u32 = PIXEL | VERTEX | TARGET | SYNC_COMPUTE_SHADING | SYNC_COPY | SYNC_EXECUTE_INDIRECT;
        match sync {
            SYNC_ALL => ALL,
            _ if sync & SYNC_ALL_SHADING != 0 => sync & !SYNC_ALL_SHADING | PIXEL | VERTEX | SYNC_COMPUTE_SHADING,
            _ => sync,
        }
    }

    fn covers(access: u32, one: u32) -> bool {
        access == ACCESS_COMMON || access & one != 0
    }

    /// Pairs of accesses, the first of one command and the second of a later one, that `list`'s
    /// barriers order, and those whose first is made visible to the second: by one barrier, or
    /// by several of which each begins where the one before it ends.
    fn ordered(list: &[Command]) -> std::collections::BTreeSet<[usize; 5]> {
        let mut pairs = std::collections::BTreeSet::new();
        // (A command's number: its place among those that are no barrier, the same in both lists.)
        let mut number = 0;
        for (i, &first) in list.iter().enumerate() {
            if matches!(first, Command::Barrier(_)) {
                continue;
            }
            for (a, &(stage, access)) in uses(first).iter().enumerate() {
                // The stages it is ordered ahead of; those and the accesses it is visible to.
                let (mut after, mut seen, mut later) = (0u32, Vec::new(), number);
                let mut flushed = false;
                for &c in &list[i + 1..] {
                    if let Command::Barrier(g) = c {
                        let before = stages(g.sync[0]);
                        if before & (stage | after) != 0 {
                            after |= stages(g.sync[1]);
                            flushed |= covers(g.access[0], access);
                            if flushed {
                                seen.push((stages(g.sync[1]), g.access[1]));
                            }
                        }
                        continue;
                    }
                    later += 1;
                    for (b, &(to, by)) in uses(c).iter().enumerate() {
                        if after & to != 0 {
                            pairs.insert([number, a, later, b, 0]);
                        }
                        if seen.iter().any(|&(s, access)| s & to != 0 && covers(access, by)) {
                            pairs.insert([number, a, later, b, 1]);
                        }
                    }
                }
            }
            number += 1;
        }
        pairs
    }

    /// The list with the barriers `barriers` puts ahead of its window draws, by the calls the
    /// engine makes as it records.
    fn recorded(commands: &[Command], barriers: Barriers) -> Vec<Vec<Command>> {
        recorded_by(commands, |_| barriers)
    }

    /// [`recorded`] with a choice for each window draw, by its number.
    fn recorded_by(commands: &[Command], barriers: impl Fn(usize) -> Barriers) -> Vec<Vec<Command>> {
        let mut windows = 0;
        let order = WindowOrder::default();
        let mut lists = vec![Vec::new()];
        for &c in commands {
            match c {
                Command::Window => {
                    windows += 1;
                    if order.needs(barriers(windows - 1)) {
                        lists.last_mut().unwrap().push(Command::Barrier(window_order()));
                        // (The barrier is noted as any other is.)
                        order.end();
                        order.begin();
                    }
                    order.draw(|| true, || order.end());
                }
                Command::Draw => order.draw(|| true, || order.end()),
                Command::StoringDraw => order.draw(|| false, || order.end()),
                Command::Dispatch | Command::Copy | Command::Barrier(_) => order.end(),
                Command::Cut => {
                    order.end();
                    lists.push(Vec::new());
                    continue;
                }
            }
            lists.last_mut().unwrap().push(c);
        }
        lists
    }

    fn barriers_in(lists: &[Vec<Command>]) -> usize {
        lists.iter().flatten().filter(|&&c| c == Command::Barrier(window_order())).count()
    }

    /// Every sequence of up to five commands, with a window draw behind it: whatever a barrier
    /// ahead of each draw orders, one ahead of each run does too.
    #[test]
    fn one_barrier_a_run_orders_all_that_one_a_draw_does() {
        let (mut sequences, mut left_out) = (0usize, 0usize);
        for len in 0..=5 {
            for mut n in 0..COMMANDS.len().pow(len) {
                let mut commands: Vec<Command> = (0..len)
                    .map(|_| {
                        let c = COMMANDS[n % COMMANDS.len()];
                        n /= COMMANDS.len();
                        c
                    })
                    .collect();
                // (Only with a window draw in it is there something to leave out.)
                if len > 0 && !commands.contains(&Command::Window) {
                    continue;
                }
                commands.push(Command::Window);
                let (each, runs) = (recorded(&commands, Barriers::Each), recorded(&commands, Barriers::Runs));
                sequences += 1;
                if barriers_in(&each) == barriers_in(&runs) {
                    assert_eq!(each, runs);
                    continue;
                }
                left_out += 1;
                for (each, runs) in each.iter().zip(&runs) {
                    assert_eq!(ordered(each), ordered(runs), "{commands:?}");
                }
            }
        }
        assert!(sequences > 60_000 && left_out > 10_000, "{sequences} {left_out}");
    }

    /// `JAXE_TURNS=window-barrier`: the choice may change between any two draws of a list.
    #[test]
    fn a_change_between_the_two_within_a_list_loses_no_order() {
        let mut mixed = 0;
        for len in 1..=4 {
            for mut n in 0..COMMANDS.len().pow(len) {
                let mut commands = vec![Command::Window];
                for _ in 0..len {
                    commands.push(COMMANDS[n % COMMANDS.len()]);
                    n /= COMMANDS.len();
                }
                let windows = commands.iter().filter(|&&c| c == Command::Window).count();
                let each = recorded(&commands, Barriers::Each);
                for runs in 1..(1 << windows) - 1 {
                    let now = recorded_by(&commands, |i| if runs >> i & 1 != 0 { Barriers::Runs } else { Barriers::Each });
                    mixed += usize::from(barriers_in(&now) < barriers_in(&each));
                    for (each, now) in each.iter().zip(&now) {
                        assert_eq!(ordered(each), ordered(now), "{commands:?} {runs:b}");
                    }
                }
            }
        }
        assert!(mixed > 1_000, "{mixed}");
    }

    /// The model sees what a rule without one of the ends would lose.
    #[test]
    fn a_run_carried_over_a_dispatch_or_a_barrier_would_lose_an_order() {
        use Command::*;
        let window = Barrier(window_order());
        let lost = |between: &[Command]| {
            let one: Vec<_> = [window, Window].iter().chain(between).chain(&[Window]).copied().collect();
            let each: Vec<_> = [window, Window].iter().chain(between).chain(&[window, Window]).copied().collect();
            ordered(&each).difference(&ordered(&one)).count()
        };
        assert!(lost(&[Dispatch]) > 0);
        // A pixel program's stores, carried into compute's scope by the title.
        let carried = COMMANDS[7];
        assert!(lost(&[StoringDraw, carried]) > 0);
        assert_eq!(lost(&[Draw]), 0);
        assert_eq!(lost(&[StoringDraw]), 0);
    }

    #[test]
    fn a_run_has_one_barrier_and_each_of_these_ends_it() {
        use Command::*;
        let count = |between: &[Command], barriers| {
            let commands: Vec<_> = [Window, Window].iter().chain(between).chain(&[Window]).copied().collect();
            barriers_in(&recorded(&commands, barriers))
        };
        for between in [&[][..], &[Draw], &[Draw, Window, Draw]] {
            assert_eq!(count(between, Barriers::Runs), 1);
            assert_eq!(count(between, Barriers::None), 0);
            let windows = between.iter().filter(|&&c| c == Window).count();
            assert_eq!(count(between, Barriers::Each), 3 + windows);
        }
        for end in COMMANDS.iter().filter(|c| !matches!(c, Window | Draw)) {
            assert_eq!(count(&[*end], Barriers::Runs), 2, "{end:?}");
        }
        let chosen = |v| chosen(v, true);
        assert_eq!([None, Some("1"), Some(""), Some(" 0 "), Some("each")].map(chosen), {
            use Barriers::*;
            [Runs, Runs, Runs, None, Each]
        });
        assert_eq!(super::chosen(None, false), Barriers::Each);
    }

    /// The list tells the run of what is recorded.
    #[test]
    #[ignore = "requires a D3D12 device with enhanced barriers"]
    fn a_list_ends_the_run_at_its_own_commands_and_barriers() {
        let host = crate::host::host().unwrap();
        let list = host.new_list().unwrap();
        let recorded = || crate::work::WINDOWS.load(Relaxed);
        let draws = |n: usize| {
            let before = recorded();
            for _ in 0..n {
                before_draw(&list);
                list.window_order.draw(|| true, || list.note_gpu_work());
            }
            recorded() - before
        };
        assert_eq!(draws(3), 1);
        assert_eq!(draws(2), 0);
        list.note_gpu_work();
        assert_eq!(draws(2), 1);
        list.note_barriers(&[], &[]);
        assert_eq!(draws(2), 1);
        crate::barriers::compute_uav_wait(&list);
        assert_eq!(draws(2), 1);
        list.close();
        list.reset();
        assert_eq!(draws(2), 1);
        list.close();
        assert_eq!(host.log_messages(), None);
    }
}
