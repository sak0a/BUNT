//! What the distant windows' draws read is written before they read it: a barrier behind the
//! culling that writes it, and one ahead of a run of the draws known to need one.
//!
//! **Behind the culling.** `CS_DistanceWindowEmissivesCulling` writes the list of the windows to
//! draw and the counts of their indirect draws, in compute. A Radeon that fetches such a count
//! before it is written draws by what the memory held: the last frame's count in play, which
//! shows as windows that flicker, and a foreign one where the game has loaded another place, up
//! to 2^32 instances, at which Windows resets the card. So the first indirect call behind a
//! culling on its list, whatever its programs, waits for it ([`before_indirect`]), or, where none
//! follows, the end of the list does ([`before_close`]). Several cullings in a row share that one
//! barrier, and none of ours is made where one of the title's names both accesses.
//!
//! **Ahead of the draws.** One barrier ahead of a run of distant window draws, not one ahead of each.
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

use crate::barriers::Global;
use crate::host::HostList;
use crate::pipeline::host::HostPipeline;

/// `JAXE_WINDOW_BARRIER`: `0` leaves the barriers out, those behind the culling as well; `each`
/// has one ahead of each draw, else one ahead of a run.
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

/// What a list knows of these barriers. One thread at a time records a list.
#[derive(Default)]
pub(crate) struct WindowOrder {
    /// The last one still stands: nothing was recorded since that could give the next one
    /// something to order.
    stands: AtomicBool,
    /// A culling has written the windows' list and counts, and no barrier behind it makes them
    /// visible to an indirect draw.
    written: AtomicBool,
}

impl WindowOrder {
    /// Something else was recorded.
    #[inline(always)]
    pub(crate) fn end(&self) {
        if self.stands.load(Relaxed) {
            self.stands.store(false, Relaxed);
        }
    }

    /// The list was opened.
    pub(crate) fn reset(&self) {
        self.end();
        self.written.store(false, Relaxed);
    }

    /// Barriers were recorded, `globals` among them.
    #[inline(always)]
    pub(crate) fn barriers(&self, globals: &[Global]) {
        self.end();
        if self.written.load(Relaxed) && globals.iter().any(shows_counts) {
            self.written.store(false, Relaxed);
        }
    }

    /// Records something with `record` that gives a later barrier nothing to order.
    pub(crate) fn through(&self, record: impl FnOnce()) {
        let stands = self.stands.load(Relaxed);
        record();
        if stands {
            self.begin();
        }
    }

    fn culled(&self) {
        self.written.store(true, Relaxed);
    }

    /// Whether a culling's writes wait for a barrier, which comes now.
    #[inline(always)]
    fn take_written(&self) -> bool {
        self.written.load(Relaxed) && self.written.swap(false, Relaxed)
    }

    /// A distant window draw comes: whether it needs a barrier. `begin` after recording it.
    fn needs(&self, barriers: Barriers) -> bool {
        match barriers {
            Barriers::None => false,
            Barriers::Each => true,
            Barriers::Runs => !self.stands.load(Relaxed),
        }
    }

    fn begin(&self) {
        self.stands.store(true, Relaxed);
    }

    /// A draw is `noted` as any command is; one that stores nothing (`plain`, asked only in a
    /// run) leaves the run as it is.
    #[inline(always)]
    fn draw(&self, plain: impl FnOnce() -> bool, noted: impl FnOnce()) {
        let stands = self.stands.load(Relaxed) && plain();
        noted();
        if stands {
            self.begin();
        }
    }
}

/// Whether `g` makes what compute wrote visible to the fetch of an indirect draw's counts and to
/// its shaders, and says so. One that names no access is not taken for it: a driver was seen to
/// let an indirect fetch go ahead of such a one (`crate::barriers`, `full_ahead_of_copies`).
fn shows_counts(g: &Global) -> bool {
    use crate::barriers::{ACCESS_INDIRECT_ARGUMENT, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS};
    use crate::barriers::{SYNC_ALL, SYNC_ALL_SHADING, SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT};
    const READS: u32 = ACCESS_INDIRECT_ARGUMENT | ACCESS_SHADER_RESOURCE;
    let [before, after] = g.sync;
    before & (SYNC_ALL | SYNC_ALL_SHADING | SYNC_COMPUTE_SHADING) != 0
        && g.access[0] & ACCESS_UNORDERED_ACCESS != 0
        && (after & SYNC_ALL != 0 || (after & SYNC_EXECUTE_INDIRECT != 0 && after & SYNC_ALL_SHADING != 0))
        && g.access[1] & READS == READS
}

/// A dispatch of `p` was recorded in `list`.
#[inline(always)]
pub(super) fn after_dispatch(list: &HostList, p: &HostPipeline) {
    if p.stages.first().is_some_and(|s| s.shader.culls_windows) {
        culled(list);
    }
}

/// (A list of the compute queue has no draws: those wait for it by the title's fence.)
fn culled(list: &HostList) {
    if list.kind == crate::allocators::DIRECT
        && jaxe_shader::emit::host_is_amd_vendor()
        && asked_for() != Barriers::None
    {
        list.window_order.culled();
    }
}

/// An indirect call comes next in `list`, and nothing of it is recorded.
#[inline(always)]
pub(super) fn before_indirect(list: &HostList) {
    if list.window_order.take_written() {
        show_counts(list);
    }
}

/// `list` closes: what comes behind it may read what it culled.
#[inline(always)]
pub(crate) fn before_close(list: &HostList) {
    if list.window_order.take_written() {
        show_counts(list);
    }
}

#[cold]
fn show_counts(list: &HostList) {
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| tracing::info!("distant windows: an indirect call waits for the culling before it (JAXE_WINDOW_BARRIER)"));
    crate::barriers::window_wait(list);
    list.window_order.begin();
}

/// Ahead of a distant window draw, with everything else it needs recorded.
pub(super) fn before_draw(list: &HostList) {
    let barriers = asked_for();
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

fn asked_for() -> Barriers {
    static CHOSEN: OnceLock<Barriers> = OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let noted = !cfg!(feature = "diagnostics") && !crate::barriers::legacy::enabled();
        let barriers = chosen(std::env::var("JAXE_WINDOW_BARRIER").ok().as_deref(), noted);
        tracing::info!(?barriers, "distant windows: barriers ahead of their draws (JAXE_WINDOW_BARRIER)");
        barriers
    })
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
    pub(super) fn note_draw<'a>(&self, p: impl Fn() -> Option<&'a HostPipeline>) {
        self.window_order.draw(|| p().is_some_and(plain), || self.note_work());
        crate::cardmarks::draw(self, &p, false);
    }

    /// [`HostList::note_draw`] for an indirect one.
    #[inline(always)]
    pub(super) fn note_indirect_draw(&self, p: &HostPipeline) {
        self.window_order.draw(|| plain(p), || self.note_work());
        crate::cardmarks::draw(self, || Some(p), true);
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
        /// An indirect draw nothing is known of: what it reads is what [`Command::Window`] does.
        Indirect,
        Dispatch,
        /// The culling that writes what the two read.
        Cull,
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
            Command::Window | Command::Indirect => &[(SYNC_EXECUTE_INDIRECT, ACCESS_INDIRECT_ARGUMENT), (VERTEX, ACCESS_SHADER_RESOURCE), READ],
            Command::Draw => &[(VERTEX, ACCESS_SHADER_RESOURCE), READ, (TARGET, 0x8)],
            Command::StoringDraw => &[READ, (PIXEL, ACCESS_UNORDERED_ACCESS)],
            Command::Dispatch | Command::Cull => &[(SYNC_COMPUTE_SHADING, ACCESS_SHADER_RESOURCE), (SYNC_COMPUTE_SHADING, ACCESS_UNORDERED_ACCESS)],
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
            if matches!(c, Command::Window | Command::Indirect | Command::Cut) && order.take_written() {
                lists.last_mut().unwrap().push(Command::Barrier(window_order()));
                order.end();
                order.begin();
            }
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
                Command::Draw | Command::Indirect => order.draw(|| true, || order.end()),
                Command::StoringDraw => order.draw(|| false, || order.end()),
                Command::Dispatch | Command::Copy => order.end(),
                Command::Cull => {
                    order.end();
                    order.culled();
                }
                Command::Barrier(g) => order.barriers(&[g]),
                Command::Cut => {
                    order.reset();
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

    /// The reads of indirect draws in `lists`, one behind the other, that no barrier puts behind
    /// the culling before them: how many.
    fn read_too_early(commands: &[Command], lists: &[Vec<Command>]) -> usize {
        let ordered = ordered(&lists.concat());
        let work: Vec<_> = commands.iter().filter(|c| !matches!(c, Command::Barrier(_) | Command::Cut)).collect();
        let mut early = 0;
        for (at, _) in work.iter().enumerate().filter(|(_, c)| matches!(c, Command::Window | Command::Indirect)) {
            if let Some(cull) = work[..at].iter().rposition(|&&c| c == Command::Cull) {
                // (Its second access is the write.)
                early += (0..3).filter(|&read| !ordered.contains(&[cull, 1, at, read, 1])).count();
            }
        }
        early
    }

    /// Every sequence of up to six of these with an indirect draw behind a culling: the draw reads
    /// what the culling wrote, whatever lies between the two and in whichever list it is.
    #[test]
    fn no_indirect_draw_reads_ahead_of_the_culling_before_it() {
        use Command::*;
        const UAV: u32 = ACCESS_UNORDERED_ACCESS;
        const READS: u32 = ACCESS_INDIRECT_ARGUMENT | ACCESS_SHADER_RESOURCE;
        let between = [
            Cull,
            Indirect,
            Window,
            Draw,
            Dispatch,
            Cut,
            // The title's: one that says all there is to say, and some that do not.
            global([SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT | SYNC_ALL_SHADING], [UAV, READS]),
            global([SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT], [UAV, ACCESS_INDIRECT_ARGUMENT]),
            global([SYNC_COPY, SYNC_ALL], [ACCESS_COPY_DEST, READS]),
        ];
        let mut sequences = 0;
        for len in 0..=4 {
            for mut n in 0..between.len().pow(len) {
                let mut commands = vec![Cull];
                for _ in 0..len {
                    commands.push(between[n % between.len()]);
                    n /= between.len();
                }
                commands.push(Indirect);
                sequences += 1;
                let lists = recorded(&commands, Barriers::Runs);
                assert_eq!(read_too_early(&commands, &lists), 0, "{commands:?} as {lists:?}");
            }
        }
        assert!(sequences > 7_000, "{sequences}");
        // As it was: a barrier ahead of the draws of one pixel program, and nothing for the others.
        assert_eq!(read_too_early(&[Cull, Indirect], &[vec![Cull, Indirect]]), 3);
        // The title's own is enough, and several cullings share one.
        assert_eq!(barriers_in(&recorded(&[Cull, Cull, Cull, Draw, Indirect, Indirect], Barriers::Runs)), 1);
        assert_eq!(recorded(&[Cull, between[6], Indirect], Barriers::Runs), [[Cull, between[6], Indirect]]);
        assert_eq!(barriers_in(&recorded(&[Dispatch, Indirect, Draw, Cut, Indirect], Barriers::Runs)), 0);
    }

    /// A barrier that names no access is not trusted with the counts.
    #[test]
    fn only_a_barrier_that_names_both_sides_shows_the_counts() {
        let full = Global { sync: [SYNC_ALL; 2], access: [ACCESS_COMMON; 2] };
        assert!(shows_counts(&window_order()) && !shows_counts(&full));
        let named = Global { access: window_order().access, ..full };
        assert!(shows_counts(&named));
        for g in [
            Global { sync: [SYNC_COPY, SYNC_ALL], ..named },
            Global { sync: [SYNC_ALL, SYNC_EXECUTE_INDIRECT], ..named },
            Global { access: [ACCESS_COPY_DEST, named.access[1]], ..named },
            Global { access: [named.access[0], ACCESS_INDIRECT_ARGUMENT], ..named },
        ] {
            assert!(!shows_counts(&g), "{g:?}");
        }
    }

    #[test]
    fn a_list_waits_for_a_culling_at_its_next_indirect_call_or_at_its_end() {
        if crate::host::test_card::apart_with(&[("JAXE_WINDOW_BARRIER", "")]) {
            return;
        }
        let host = crate::host::stand_in::install();
        let waits = |list: &HostList| {
            let all = crate::host::stand_in::globals(windows::core::Interface::as_raw(&list.list) as usize);
            all.iter().filter(|&&g| g == window_order()).count()
        };
        // Another card's: as it was.
        jaxe_shader::emit::set_host_amd(false);
        let list = host.new_list().unwrap();
        culled(&list);
        before_indirect(&list);
        list.close();
        assert_eq!(waits(&list), 0);
        jaxe_shader::emit::set_host_amd(true);
        let list = host.new_list().unwrap();
        before_indirect(&list);
        assert_eq!(waits(&list), 0, "nothing is culled");
        culled(&list);
        culled(&list);
        assert_eq!(waits(&list), 0);
        before_indirect(&list);
        before_indirect(&list);
        assert_eq!(waits(&list), 1);
        // The title orders it itself.
        culled(&list);
        list.note_barriers(&[window_order()], &[]);
        before_indirect(&list);
        assert_eq!(waits(&list), 1);
        culled(&list);
        list.close();
        assert_eq!(waits(&list), 2, "a later list may read it");
        // A list taken up again knows nothing of it.
        let list = host.new_list().unwrap();
        list.window_order.culled();
        list.window_order.reset();
        list.close();
        assert_eq!(waits(&list), 0);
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
