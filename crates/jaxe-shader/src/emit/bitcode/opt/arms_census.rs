//! What the translator's next rules would find in the title's programs: a count, off any card and out of the game
//! (`tools/lap/shader-rules/run.ps1`). It reads the programs the game made on this PC and prints numbers by their hash alone.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::{Ground, LOOKS, NONE, Twins, Ways};
use crate::emit::bitcode::opt::{Effect, Module};
use crate::emit::bitcode::{Const, Op, V, for_each_operand};

thread_local! {
    /// Filled by the next translation of this thread, if asked.
    static LOOK: RefCell<Option<Row>> = const { RefCell::new(None) };
}

/// A piece in two arms.
#[derive(Clone, Debug)]
struct Found {
    once: usize,
    reads: usize,
    joins: usize,
    blocks: usize,
    loops: u32,
    ways: Ways,
    /// The lanes of a wave can part there.
    parts: bool,
    why: BTreeSet<&'static str>,
}

impl Found {
    /// Whether the rule would write it once, and a card gain by it.
    fn counts(&self) -> bool {
        self.why.is_empty() && self.parts && self.ways != Ways::Apart
    }
}

#[derive(Clone, Debug, Default)]
struct Row {
    wave: Option<u32>,
    lanes: bool,
    insts: usize,
    /// Reads of memory (the lists are not in it), and those that read again what another read of the program does.
    reads: usize,
    reads_again: usize,
    /// Views made, reads of our lists for them, and the instructions all this takes.
    views: usize,
    lists: usize,
    view_work: usize,
    /// Instructions in a run of `RUN` that stands earlier in the program too.
    again: usize,
    /// Blocks that ask again what is known on the way to them, and what they join.
    asked: [usize; 2],
    /// Instructions as they are, with no block ahead of a join that only hands on, then past those blocks, then with each
    /// piece in two arms once; how many pieces those were, and the reads left.
    sizes: [usize; 3],
    written: usize,
    left: usize,
    arms: Vec<Found>,
    capped: bool,
}

const RUN: usize = 24;

impl Module {
    /// Called for a finished module (`emit/shader.rs`).
    pub(in crate::emit) fn count_rules(&self, wave: Option<u32>) {
        LOOK.with_borrow_mut(|look| {
            if look.is_some() {
                let mut row = self.rules_found(wave);
                let passes = crate::emit::shader_opt() & super::super::MODULE;
                let size = |m: &Module| m.dominator_tree().order.iter().map(|&b| m.blocks[b].phis.len() + m.blocks[b].body.len() + 1).sum();
                let mut plain = self.clone();
                plain.tidy_joins(passes);
                plain.end_together();
                plain.merge_linear_blocks();
                let mut nested = self.clone();
                row.asked = nested.plain_arms(passes);
                nested.arms_found(&mut row);
                let mut once = self.clone();
                row.written = once.write_arms_once(passes);
                let once = if row.written > 0 { once } else { nested.clone() };
                row.sizes = [size(&plain), size(&nested), size(&once)];
                let g = Ground::of(&once);
                row.left = g.tree.order.iter().flat_map(|&b| &once.blocks[b].body).filter(|&&i| once.class(&g.effects, i) == Effect::Reads).count();
                *look = Some(row);
            }
        });
    }

    fn rules_found(&self, wave: Option<u32>) -> Row {
        let g = Ground::of(self);
        if std::env::var_os("DBG").is_some() { for &b in &g.tree.order { eprintln!("pair B{b}: {} phis, {} body, {:?}", self.blocks[b].phis.len(), self.blocks[b].body.len(), self.blocks[b].term); // DBG
            if let Some(crate::emit::bitcode::Term::CondBr(V::Inst(c), ..)) = self.blocks[b].term { eprintln!("pair    {:?} in B{}", self.insts[c as usize].op, g.home[c as usize][0]); } } } // DBG
        let all: Vec<u32> = g.tree.order.iter().flat_map(|&b| self.blocks[b].phis.iter().chain(&self.blocks[b].body)).copied().collect();
        let mut row = Row { wave, lanes: self.usage().wave_ops, insts: all.len() + g.tree.order.len(), ..Row::default() };

        // The same value by the same operations, wherever it is made.
        let mut number = vec![0u64; self.insts.len()];
        let of = |number: &[u64], v: V| match v {
            V::Inst(i) => number[i as usize],
            v => hash(v),
        };
        let mut seen = HashSet::new();
        for &i in &all {
            let inst = &self.insts[i as usize];
            let class = self.class(&g.effects, i);
            let mut h = DefaultHasher::new();
            if matches!(inst.op, Op::Phi(_)) || matches!(class, Effect::Writes | Effect::Lanes) {
                i.hash(&mut h);
            } else {
                self.form(i).hash(&mut h);
                for_each_operand(&inst.op, |v| of(&number, v).hash(&mut h));
            }
            number[i as usize] = h.finish();
            if class == Effect::Reads {
                row.reads += 1;
                row.reads_again += usize::from(!seen.insert(number[i as usize]));
            }
        }

        // What only views are made from.
        let mut for_views = vec![false; self.insts.len()];
        for &i in all.iter().rev() {
            let name = match &self.insts[i as usize].op {
                Op::Call(f, _) => self.short(*f),
                _ => "",
            };
            let made = name.starts_with("createHandleFrom") || name == "annotateHandle";
            row.views += usize::from(name == "createHandleFromHeap");
            let readers = &g.readers[i as usize];
            let only = !readers.is_empty() && readers.iter().all(|&r| for_views[r as usize]);
            let list = self.is_host_table_read(i);
            row.lists += usize::from(list);
            for_views[i as usize] = made || list || only && self.class(&g.effects, i) == Effect::Pure;
            row.view_work += usize::from(for_views[i as usize]);
        }

        // Runs that stand more than once.
        let forms: Vec<u64> = all.iter().map(|&i| self.form(i)).collect();
        let mut runs = HashMap::new();
        let mut covered = vec![false; forms.len()];
        for (at, run) in forms.windows(RUN).enumerate() {
            match runs.entry(hash(run)) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(at);
                }
                std::collections::hash_map::Entry::Occupied(e) if *e.get() + RUN <= at => covered[at..at + RUN].fill(true),
                _ => {}
            }
        }
        row.again = covered.iter().filter(|&&c| c).count();
        row
    }

    fn arms_found(&self, row: &mut Row) {
        let g = Ground::of(self);
        // Pieces in two arms: first what may be moved, then, of the rest, what a rule holds.
        let mut gone = HashSet::new();
        for lenient in [false, true] {
            let mut looks = 0;
            for blocks in self.may_be_twins(&g).values() {
                for (n, &a) in blocks.iter().enumerate() {
                    for &b in &blocks[n + 1..] {
                        if gone.contains(&a) || gone.contains(&b) {
                            continue;
                        }
                        looks += 1;
                        if looks > LOOKS {
                            row.capped = true;
                            break;
                        }
                        let Some(t) = self.twins(&g, a, b, lenient) else { continue };
                        if t.once < 8 || lenient && t.why.is_empty() {
                            continue;
                        }
                        row.arms.push(self.found(&g, &t));
                        for &y in t.to.values() {
                            gone.insert(y);
                        }
                    }
                }
            }
        }
    }

    fn found(&self, g: &Ground, t: &Twins) -> Found {
        Found {
            once: t.once,
            reads: t.reads,
            joins: t.joins,
            blocks: t.to.len(),
            loops: g.deep[t.split],
            ways: self.ways_past(g, t),
            parts: self.lanes_part(g, t.split),
            why: t.why.clone(),
        }
    }

    /// An instruction without the values it takes.
    fn form(&self, i: u32) -> u64 {
        let inst = &self.insts[i as usize];
        let mut h = DefaultHasher::new();
        inst.ty.hash(&mut h);
        std::mem::discriminant(&inst.op).hash(&mut h);
        match &inst.op {
            Op::Bin(o, ..) => (*o as u8).hash(&mut h),
            Op::Cmp(p, ..) => p.hash(&mut h),
            Op::Cast(c, _) => (*c as u8).hash(&mut h),
            Op::Extract(_, n) => n.hash(&mut h),
            Op::Call(f, _) => f.hash(&mut h),
            _ => {}
        }
        for_each_operand(&inst.op, |v| match v {
            V::Const(c) => match &self.consts[c as usize].1 {
                Const::Int(x) => x.hash(&mut h),
                Const::Float(x) => x.hash(&mut h),
                _ => c.hash(&mut h),
            },
            V::Inst(_) => NONE.hash(&mut h),
            v => v.hash(&mut h),
        });
        h.finish()
    }
}

fn hash(x: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

/// Milliseconds of a frame by program on an RX 9070 XT at 2560x1440, from 0.05 ms (1 January 2027). Of a pipeline of two
/// programs all of it stands at the pixel program. `true`: the engine has a text of its own for it, so no rule here helps.
const TIMES: &[(&str, f64, bool)] = &[
    ("2dc364df", 0.401, true),
    ("776d835d", 0.296, false),
    ("191ecaed", 0.241, true),
    ("34fb51b8", 0.236, true),
    ("6d7fe774", 0.233, true),
    ("1cd9bc63", 0.229, false),
    ("87df9971", 0.202, false),
    ("89069e13", 0.191, false),
    ("43e24028", 0.178, false),
    ("8cb27ccf", 0.177, true),
    ("f0c91b4d", 0.165, true),
    ("940c2635", 0.165, true),
    ("271a87c5", 0.150, false),
    ("b3756505", 0.148, false),
    ("6318f669", 0.146, false),
    ("19acd330", 0.145, false),
    ("8bbcbda6", 0.140, false),
    ("a53a7977", 0.130, false),
    ("60aa3af5", 0.126, false),
    ("9938c251", 0.122, false),
    ("71883e40", 0.118, true),
    ("6f225b64", 0.118, false),
    ("3d002bca", 0.116, false),
    ("7bdefdfd", 0.113, false),
    ("f753697c", 0.113, false),
    ("f22a76fc", 0.108, true),
    ("c89f7bd3", 0.108, false),
    ("5a51983c", 0.102, false),
    ("57724872", 0.102, false),
    ("2fe07814", 0.099, false),
];

/// One program, counted.
struct Program {
    name: String,
    stage: crate::native::HwStage,
    wave64: bool,
    /// Tests of a float's class the title's own code makes.
    classes: usize,
    row: Row,
}

fn count(input: &[u8]) -> Option<Program> {
    let c = crate::Container::parse(input).ok()?;
    let native = crate::emit::translated_program(&c).ok()?;
    let classes = crate::spill::build(&native)
        .map(|p| p.blocks.iter().flat_map(|b| &b.insts).filter(|i| i.name().starts_with("v_cmp") && i.name().contains("_class_")).count())
        .unwrap_or(0);
    LOOK.set(Some(Row::default()));
    let made = crate::emit::translate(input);
    let row = LOOK.take()?;
    made.ok()?;
    (row.insts > 0).then(|| Program {
        name: blake3::hash(input).to_hex()[..16].to_owned(),
        stage: native.stage,
        wave64: native.wave64,
        classes,
        row,
    })
}

/// What a rule could take from one program at most, as a share of its instructions.
const RULES: [(&str, fn(&Program) -> f64); 5] = [
    ("A views handed over directly", |p| p.row.view_work as f64),
    // (twenty instructions in place of one)
    ("B tests of a float's class", |p| p.classes as f64 * 19.0),
    // (three of what a slot of a list takes)
    ("C the place in our lists", |p| p.row.lists as f64 * 3.0),
    ("N an else beside its if", |p| p.row.sizes[0].saturating_sub(p.row.sizes[1]) as f64),
    ("E pieces in two arms once", |p| p.row.sizes[1].saturating_sub(p.row.sizes[2]) as f64),
];

fn line(p: &Program) -> String {
    let r = &p.row;
    let of = |held: bool| {
        let all: Vec<&Found> = r.arms.iter().filter(|f| if held { !f.why.is_empty() } else { f.counts() }).collect();
        let sum = |x: fn(&Found) -> usize| all.iter().map(|f| x(f)).sum::<usize>();
        (all.len(), sum(|f| f.once), sum(|f| f.reads), all.iter().map(|f| f.once).max().unwrap_or(0), all.iter().map(|f| f.loops).max().unwrap_or(0))
    };
    let (n, once, reads, largest, loops) = of(false);
    let (held, held_once, ..) = of(true);
    let why: BTreeSet<_> = r.arms.iter().flat_map(|f| f.why.iter().copied()).collect();
    let alone = r.arms.iter().filter(|f| f.why.is_empty() && !f.counts()).map(|f| f.once).sum::<usize>();
    format!(
        "{:?} {} {:5} | {:3} | {:3} {:3} {:4} | {:4} {:3} | {:3} {:4} | {:2} {:5} | {:2} {:5} {:3} {:5} {:2} | {:2} {:5} {} | {:5} | {:5}{}",
        p.stage,
        match (p.wave64, r.wave) {
            (wide, None) => if wide { "64 -" } else { "32 -" },
            (true, _) => "64 n",
            (false, _) => "32 n",
        },
        r.insts,
        p.classes,
        r.views,
        r.lists,
        r.view_work,
        r.reads,
        r.reads_again,
        r.asked[0],
        r.asked[1],
        r.written,
        r.sizes[2],
        n,
        once,
        reads,
        largest,
        loops,
        held,
        held_once,
        if why.is_empty() { "-".into() } else { why.into_iter().collect::<Vec<_>>().join("+") },
        alone,
        r.again,
        if r.capped { " (not all looked at)" } else { "" }
    )
}

/// Counts every program of the cache and says which rule is worth building.
#[test]
#[ignore = "requires JAXE_TEST_SHADER_CACHE, a created-shaders.bin of the title's programs"]
fn what_the_next_rules_would_find() {
    use crate::emit;
    let files: Vec<_> = std::env::split_paths(&std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap()).collect();
    emit::set_host_amd(true);
    emit::set_host_rdna(true);
    emit::set_host_max_wave(64);
    emit::set_host_native_16bit(true);
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(606_782);
    let data: Vec<_> = files.iter().map(|f| std::fs::read(f).unwrap()).collect();
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    for data in &data {
        let mut records = data.strip_prefix(b"VICPSHD1").expect("created-shaders.bin");
        while let Some((size, rest)) = records.split_first_chunk::<4>() {
            let Some((input, next)) = rest.split_at_checked(u32::from_le_bytes(*size) as usize) else { break };
            records = next;
            if seen.insert(*blake3::hash(input).as_bytes()) {
                order.push(input);
            }
        }
    }
    let start = std::time::Instant::now();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(32);
    let mut all: Vec<Program> = std::thread::scope(|s| {
        let of: Vec<_> = (0..workers)
            .map(|_| {
                std::thread::Builder::new()
                    .stack_size(64 << 20)
                    .spawn_scoped(s, || {
                        let mut out = Vec::new();
                        while let Some(input) = order.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                            out.extend(std::panic::catch_unwind(|| count(input)).ok().flatten());
                        }
                        out
                    })
                    .unwrap()
            })
            .collect();
        of.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    all.sort_by(|a, b| a.name.cmp(&b.name));
    println!("{} programs, {} counted, {:.0} s", order.len(), all.len(), start.elapsed().as_secs_f64());
    report(&all);
    assert!(!all.is_empty());
}

fn report(all: &[Program]) {
    println!("hash     ms    stage, lanes (n: named), instructions | class tests | views made, reads of our lists, all that takes | reads, again | tests asked again, values joined there | pieces written once, instructions then | in two arms: pieces, instructions, reads, largest, loops deep | held by a rule: pieces, instructions, which | of no use alone | in runs of {RUN} that stand twice");
    let time = |p: &Program| TIMES.iter().find(|t| p.name.starts_with(t.0));
    for (name, ms, own) in TIMES {
        match all.iter().find(|p| p.name.starts_with(name)) {
            Some(p) => println!("{name} {ms:.3}{} {}", if *own { "t" } else { " " }, line(p)),
            None => println!("{name} {ms:.3}{} not among them", if *own { "t" } else { " " }),
        }
    }
    println!("(t: the engine has a text of its own for it)");
    for (stage, what) in [("Cs", "compute"), ("Ps", "pixel"), ("Ms", "mesh"), ("Vs", "vertex")] {
        let of: Vec<&Program> = all.iter().filter(|p| format!("{:?}", p.stage) == stage).collect();
        let sum = |x: &dyn Fn(&Program) -> f64| of.iter().map(|p| x(p)).sum::<f64>() + 0.0;
        let insts = sum(&|p| p.row.insts as f64).max(1.0);
        println!(
            "all {what}: {} programs, {insts:.0} instructions. {}. With a piece in two arms {}, held by a rule {}, 32 lanes not named {}",
            of.len(),
            RULES.map(|(name, x)| format!("{}: {:.1} %", &name[..1], 100.0 * sum(&x) / insts)).join(", "),
            of.iter().filter(|p| p.row.arms.iter().any(Found::counts)).count(),
            of.iter().filter(|p| p.row.arms.iter().any(|f| !f.why.is_empty())).count(),
            of.iter().filter(|p| !p.wave64 && p.row.wave.is_none() && !p.row.lanes).count(),
        );
    }
    let mut most: Vec<&Program> = all.iter().filter(|p| time(p).is_none()).collect();
    most.sort_by_key(|p| std::cmp::Reverse(RULES[4].1(p) as u64));
    println!("most in two arms, of the others:");
    for p in most.iter().take(12) {
        println!("{}       {}", p.name, line(p));
    }
    let mut held = BTreeMap::<&str, [usize; 2]>::new();
    for f in all.iter().flat_map(|p| &p.row.arms) {
        for why in &f.why {
            let n = held.entry(why).or_default();
            n[0] += 1;
            n[1] += f.once;
        }
    }
    println!("held by a rule, pieces and instructions: {held:?}");

    // At the most, as if every instruction took the same time and every wave went both ways.
    let known: Vec<(&Program, f64)> = all.iter().filter_map(|p| time(p).filter(|t| !t.2).map(|t| (p, t.1))).collect();
    let sum: f64 = known.iter().map(|k| k.1).sum();
    println!("The {} programs with a time and no text of ours take {sum:.2} ms. At most could come from them:", known.len());
    for (name, x) in RULES {
        let gain = |stages: &[&str]| {
            known.iter().filter(|(p, _)| stages.contains(&format!("{:?}", p.stage).as_str())).map(|(p, ms)| ms * (x(p) / p.row.insts as f64).min(1.0)).sum::<f64>() + 0.0
                + 0.0
        };
        let (c, d) = (gain(&["Cs"]), gain(&["Ps", "Ms", "Vs"]));
        println!("  {name}: {:.3} ms ({c:.3} compute, {d:.3} pixel). {}", c + d, if c + d >= 0.1 { "Worth building." } else if c + d >= 0.03 { "Only if it is cheap." } else { "Not worth it." });
    }
    let reads: f64 = known.iter().map(|(p, ms)| ms * p.row.reads.saturating_sub(p.row.left) as f64 / p.row.reads.max(1) as f64).sum::<f64>() + 0.0;
    println!("  (E by its reads alone: {reads:.3} ms)");
    let wide: f64 = known.iter().filter(|(p, _)| !p.wave64 && p.row.wave.is_none() && !p.row.lanes).map(|k| k.1).sum::<f64>() + 0.0;
    println!("  D programs of 32 lanes whose width we do not name: {wide:.3} ms of work. What naming it does only a card can say.");
}
