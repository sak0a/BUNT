//! What a compiled ray program does to come to an end, read from DXC's listing (`dxc -dumpbin`): that every loop has
//! a count that ends it, and that a ray is asked for its numbers before it is traced. The build script compares a
//! tight ray text with today's by it (`tight_guards`), for the same guards.
//!
//! It reads the program's ways, not its spelling: the blocks, which of them come before which, and the values the
//! branches hang on. So it does not matter how a text writes a guard. What it cannot follow it calls missing.

use std::collections::HashMap;

/// A place in the program: its instructions, where it goes, and the value that picks between two ways.
#[derive(Default)]
struct Block<'a> {
    lines: Vec<&'a str>,
    to: Vec<usize>,
    from: Vec<usize>,
    /// The value, the way where it is true, the way where it is not.
    branch: Option<(&'a str, usize, usize)>,
    /// The last block every way here goes through.
    before: usize,
}

/// How a loop ends at the latest: `Some(n)` after `n` turns, give or take the one it is asked in, `None` where the
/// count runs against a value of the title.
type Stop = Option<u64>;

/// What is known of a number: `Some nonzero`: of these at least one.
#[derive(Clone, PartialEq)]
enum Known<'a> {
    Finite(&'a str),
    Ordered(&'a str),
    SomeNonzero(Vec<&'a str>),
}

/// What a ray is asked before it is traced.
const ASKED: [&str; 4] =
    ["an infinity or a NaN in its numbers", "a NaN in its numbers", "a length that is no number", "a direction of zeros"];

/// What keeps a ray program from running without an end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guards {
    /// Each ray, and which of [`ASKED`] it was asked.
    pub rays: Vec<[bool; 4]>,
    /// How each loop that walks a ray's candidates ends at the latest, and how the others do.
    pub walks: Vec<Stop>,
    pub others: Vec<Stop>,
    /// The places where a walk is ended by hand (`Abort`).
    pub aborts: usize,
}

struct Listing<'a> {
    blocks: Vec<Block<'a>>,
    /// The block of each label.
    names: HashMap<&'a str, usize>,
    /// What makes each value, and where.
    values: HashMap<&'a str, (usize, &'a str)>,
}

/// The name that begins at `text`: `%12`, or a number.
fn word(text: &str) -> &str {
    text.split([',', ' ', ')', ']']).next().unwrap_or_default()
}

/// The operands behind the type: `and i1 %1, %2` gives `%1` and `%2`.
fn operands(make: &str) -> Option<(&str, &str)> {
    let (first, second) = make.split_once(", ")?;
    Some((first.rsplit(' ').next()?, word(second)))
}

fn number(text: &str) -> Option<u64> {
    text.parse::<i64>().ok().map(|n| if n < 0 { u64::from(n as u32) } else { n as u64 })
}

/// The arguments of a call of `@dx.op.<name>`, each without its type.
fn call<'a>(make: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let at = make.find("@dx.op.")?;
    let rest = make[at + 7..].strip_prefix(name)?;
    let args = rest[rest.find('(')? + 1..].split(')').next()?;
    (rest.starts_with(['.', '('])).then(|| args.split(", ").filter_map(|a| a.rsplit(' ').next()).collect())
}

impl<'a> Listing<'a> {
    fn read(text: &'a str) -> Result<Self, String> {
        let body = text.split("\ndefine void @main() {\n").nth(1).and_then(|t| t.split("\n}").next());
        let body = body.ok_or("it has no main()")?;
        let mut names = HashMap::from([("0", 0)]);
        let mut blocks = vec![Block::default()];
        for line in body.lines() {
            if let Some(label) = line.strip_prefix("; <label>:") {
                names.insert(word(label), blocks.len());
                blocks.push(Block::default());
            } else if !line.trim().is_empty() {
                blocks.last_mut().unwrap().lines.push(line.trim());
            }
        }
        let mut values = HashMap::new();
        for at in 0..blocks.len() {
            let goes: Vec<usize> = blocks[at]
                .lines
                .iter()
                .filter(|l| !l.contains(" = "))
                .flat_map(|l| l.split("label ").skip(1))
                .filter_map(|n| names.get(word(n).trim_start_matches('%')).copied())
                .collect();
            let last = blocks[at].lines.iter().rev().find_map(|l| l.strip_prefix("br i1 "));
            if let Some(value) = last
                && goes.len() == 2
            {
                blocks[at].branch = Some((word(value), goes[0], goes[1]));
            }
            for line in &blocks[at].lines {
                if let Some((name, make)) = line.split_once(" = ") {
                    values.insert(name, (at, make));
                }
            }
            for &to in &goes {
                blocks[to].from.push(at);
            }
            blocks[at].to = goes;
        }
        let mut listing = Self { blocks, names, values };
        listing.order()?;
        Ok(listing)
    }

    /// Finds `before` for each block, and refuses ways that go back to the middle of a loop.
    fn order(&mut self) -> Result<(), String> {
        let n = self.blocks.len();
        let (mut row, mut seen, mut todo) = (Vec::new(), vec![false; n], vec![(0, 0)]);
        seen[0] = true;
        while let Some((at, next)) = todo.pop() {
            if let Some(&to) = self.blocks[at].to.get(next) {
                todo.push((at, next + 1));
                if !std::mem::replace(&mut seen[to], true) {
                    todo.push((to, 0));
                }
            } else {
                row.push(at);
            }
        }
        row.reverse();
        let mut place = vec![usize::MAX; n];
        row.iter().enumerate().for_each(|(i, &at)| place[at] = i);
        let mut before = vec![usize::MAX; n];
        before[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &at in &row[1..] {
                let mut new = usize::MAX;
                for &from in self.blocks[at].from.iter().filter(|&&f| before[f] != usize::MAX) {
                    let (mut a, mut b) = (from, if new == usize::MAX { from } else { new });
                    while a != b {
                        if place[a] > place[b] { a = before[a] } else { b = before[b] }
                    }
                    new = a;
                }
                changed |= before[at] != new;
                before[at] = new;
            }
        }
        for (block, before) in self.blocks.iter_mut().zip(before) {
            block.before = before;
        }
        for &at in &row {
            if self.blocks[at].to.iter().any(|&to| place[to] <= place[at] && !self.leads(to, at)) {
                return Err("a loop with two ways in".to_owned());
            }
        }
        Ok(())
    }

    /// Whether every way to `b` goes through `a`.
    fn leads(&self, a: usize, b: usize) -> bool {
        let mut at = b;
        while at != a {
            if at == 0 || at == usize::MAX {
                return false;
            }
            at = self.blocks[at].before;
        }
        true
    }

    fn make(&self, value: &str) -> &'a str {
        self.values.get(value).map_or("", |v| v.1)
    }

    /// The ways a phi takes: each value and the block it comes from.
    fn phi(&self, make: &'a str) -> Option<Vec<(&'a str, usize)>> {
        make.strip_prefix("phi ")?
            .split("[ ")
            .skip(1)
            .map(|way| {
                let (value, from) = way.split_once(", ")?;
                Some((value, *self.names.get(word(from).trim_start_matches('%'))?))
            })
            .collect()
    }

    /// Each loop: its first block, the ends of its turns, and its blocks.
    fn loops(&self) -> Vec<(usize, Vec<usize>, Vec<bool>)> {
        let mut found = Vec::new();
        for (head, block) in self.blocks.iter().enumerate() {
            let ends: Vec<usize> = block.from.iter().copied().filter(|&from| self.leads(head, from)).collect();
            if ends.is_empty() {
                continue;
            }
            let mut inside = vec![false; self.blocks.len()];
            inside[head] = true;
            let mut todo = ends.clone();
            while let Some(at) = todo.pop() {
                if !std::mem::replace(&mut inside[at], true) {
                    todo.extend(&self.blocks[at].from);
                }
            }
            found.push((head, ends, inside));
        }
        found
    }

    /// What ends the loop whatever else happens: a way out on every turn, taken at the latest when a count is full.
    fn stop(&self, (head, ends, inside): &(usize, Vec<usize>, Vec<bool>)) -> Option<Stop> {
        let of = (*head, inside.as_slice());
        let every_turn = |at: &usize| inside[*at] && ends.iter().all(|&end| self.leads(*at, end));
        let stops = (0..self.blocks.len()).filter(every_turn).filter_map(|at| {
            let (value, yes, no) = self.blocks[at].branch?;
            (inside[yes] != inside[no]).then(|| self.full(value, !inside[yes], of)).flatten()
        });
        // The one that ends it first, as far as a number is known.
        stops.min_by_key(|stop| stop.unwrap_or(u64::MAX))
    }

    /// Whether `value` is `want` at the latest when a count of the loop is full, and when that is.
    fn full(&self, value: &'a str, want: bool, of: (usize, &[bool])) -> Option<Stop> {
        let make = self.make(value);
        let either = |a: Option<Stop>, b: Option<Stop>| match (a, b) {
            (Some(a), Some(b)) => Some(if a.unwrap_or(u64::MAX) < b.unwrap_or(u64::MAX) { a } else { b }),
            (a, b) => a.or(b),
        };
        let both = |a: Option<Stop>, b: Option<Stop>| Some(a?.zip(b?).map(|(a, b)| a.max(b)));
        if let Some((a, b)) = make.strip_prefix("and i1 ").and(operands(make)) {
            let (a, b) = (self.full(a, want, of), self.full(b, want, of));
            return if want { both(a, b) } else { either(a, b) };
        }
        if let Some((a, b)) = make.strip_prefix("or i1 ").and(operands(make)) {
            let (a, b) = (self.full(a, want, of), self.full(b, want, of));
            return if want { either(a, b) } else { both(a, b) };
        }
        if let Some((a, "true")) = make.strip_prefix("xor i1 ").and(operands(make)) {
            return self.full(a, !want, of);
        }
        let (kind, rest) = make.strip_prefix("icmp ")?.split_once(' ')?;
        let (a, b) = operands(rest)?;
        let turned = self.counts(b, of.0);
        let (count, limit) = if turned { (b, a) } else { (a, b) };
        let outside = number(limit).is_some() || self.values.get(limit).is_some_and(|v| !of.1[v.0]);
        if !outside || !self.counts(count, of.0) {
            return None;
        }
        // What the question says of a count that has passed the limit (or, for `eq` and `ne`, meets it on its way).
        let past = match kind {
            "eq" => true,
            "ne" => false,
            "ult" | "ule" | "slt" | "sle" => turned,
            "ugt" | "uge" | "sgt" | "sge" => !turned,
            _ => return None,
        };
        (past == want).then(|| self.most(limit))
    }

    /// Whether `value` grows by one with every turn of the loop that begins at `head`, from 0.
    fn counts(&self, value: &'a str, head: usize) -> bool {
        let next = |value: &'a str| {
            let (start, step) = self.make(value).strip_prefix("add ").and_then(operands)?;
            (step == "1").then_some(start)
        };
        let start = next(value).unwrap_or(value);
        let Some(&(at, make)) = self.values.get(start) else { return false };
        at == head
            && self.phi(make).is_some_and(|ways| {
                ways.iter().all(|&(way, from)| {
                    if self.leads(head, from) { next(way) == Some(start) } else { way == "0" }
                })
            })
    }

    /// The most `value` can be, where a number holds it.
    fn most(&self, value: &'a str) -> Stop {
        let held = || call(self.make(value), "binary.i32").filter(|args| args[0] == "40");
        number(value).or_else(|| held()?[1..].iter().filter_map(|v| number(v)).min())
    }

    /// What is known in block `at`, from the branches that lead there.
    fn known(&self, at: usize) -> Vec<Known<'a>> {
        let (mut all, mut at) = (Vec::new(), at);
        while at != 0 {
            let before = self.blocks[at].before;
            if let Some((value, yes, no)) = self.blocks[before].branch
                && yes != no
                && (yes == at || no == at)
                && self.blocks[at].from.len() == 1
            {
                self.says(value, yes == at, &mut all);
            }
            at = before;
        }
        all
    }

    /// What `value` being `is` says of numbers.
    fn says(&self, value: &'a str, is: bool, all: &mut Vec<Known<'a>>) {
        let make = self.make(value);
        if let Some(args) = call(make, "isSpecialFloat.f32") {
            match (args[0], is) {
                ("10", true) => all.push(Known::Finite(args[1])),
                ("8", false) => all.push(Known::Ordered(args[1])),
                _ => {}
            }
            return;
        }
        if let Some(ways) = self.phi(make) {
            // What the last turn of a loop said was about its own numbers, not about this turn's.
            let here = self.values[value].0;
            if ways.iter().any(|&(_, from)| self.leads(here, from)) {
                return;
            }
            // The ways that give the other answer were not taken. Of the others, what all of them say.
            let other = if is { "false" } else { "true" };
            let mut told = ways.into_iter().filter(|way| way.0 != other).map(|(way, from)| {
                let mut told = self.known(from);
                if let Some((value, yes, no)) = self.blocks[from].branch
                    && yes != no
                {
                    self.says(value, yes == here, &mut told);
                }
                self.says(way, is, &mut told);
                told
            });
            if let Some(first) = told.next() {
                let first = told.fold(first, |a, b| a.into_iter().filter(|k| b.contains(k)).collect());
                all.extend(first);
            }
            return;
        }
        let Some((a, b)) = operands(make) else { return };
        if let Some(kind) = make.strip_prefix("fcmp ").map(|m| m.trim_start_matches("fast "))
            && ["oeq", "ogt", "oge", "olt", "ole", "one"].iter().any(|k| kind.starts_with(k)) == is
        {
            // True only where neither is a NaN, and the `u` ones are false only there.
            all.extend([Known::Ordered(a), Known::Ordered(b)]);
        }
        match (make.split(" i1 ").next().unwrap(), is) {
            ("and", true) | ("or", false) => {
                self.says(a, is, all);
                self.says(b, is, all);
            }
            ("xor", _) if b == "true" => self.says(a, !is, all),
            _ => {}
        }
        let mut zeros = Vec::new();
        if self.nonzero(value, is, &mut zeros) {
            all.push(Known::SomeNonzero(zeros));
        }
        // The size of a number's bits against the infinity's.
        let Some((kind, _)) = make.strip_prefix("icmp ").and_then(|m| m.split_once(' ')) else { return };
        match (kind, a, b, is) {
            ("ult", bits, "2139095040", true) | ("ugt", bits, "2139095039", false) => self.each(bits, Known::Finite, all),
            ("ult", bits, "2139095041", true) | ("ugt", bits, "2139095040", false) => self.each(bits, Known::Ordered, all),
            ("eq", bits, "2139095040", false) | ("ne", bits, "2139095040", true) => {
                if let Some(v) = self.masked(bits, "2139095040") {
                    all.push(Known::Finite(v));
                }
            }
            _ => {}
        }
    }

    /// The float whose bits under `mask` are `value`.
    fn masked(&self, value: &'a str, mask: &str) -> Option<&'a str> {
        let (bits, by) = self.make(value).strip_prefix("and i32 ").and(operands(self.make(value)))?;
        (by == mask).then(|| self.make(bits).strip_prefix("bitcast float ").map(word)).flatten()
    }

    /// What is said of the largest of some floats' bits is said of each.
    fn each(&self, bits: &'a str, what: fn(&'a str) -> Known<'a>, all: &mut Vec<Known<'a>>) {
        if let Some(args) = call(self.make(bits), "binary.i32").filter(|args| args[0] == "39") {
            self.each(args[1], what, all);
            self.each(args[2], what, all);
        } else if let Some(v) = self.masked(bits, "2147483647").or_else(|| self.masked(bits, "2139095040")) {
            all.push(what(v));
        }
    }

    /// Whether `value` is no infinity and no NaN.
    fn finite(&self, value: &'a str, known: &[Known<'a>]) -> bool {
        // A number is written out, or as the bits of a double.
        let bits = value.strip_prefix("0x").and_then(|v| u64::from_str_radix(v, 16).ok());
        let is = bits.map(f64::from_bits).or_else(|| value.parse().ok());
        is.is_some_and(f64::is_finite) || known.contains(&Known::Finite(value))
    }

    /// Whether `value` is no NaN: it was asked, or is a sum or product of finite numbers, or one of two that are none.
    fn ordered(&self, value: &'a str, known: &[Known<'a>]) -> bool {
        if self.finite(value, known) || known.contains(&Known::Ordered(value)) {
            return true;
        }
        let make = self.make(value);
        if let Some(of) = make.strip_prefix("select i1 ") {
            let of: Vec<&str> = of.split(", ").filter_map(|a| a.rsplit(' ').next()).collect();
            let [by, yes, no] = of[..] else { return false };
            let with = |is: bool| {
                let mut known = known.to_vec();
                self.says(by, is, &mut known);
                known
            };
            return self.ordered(yes, &with(true)) && self.ordered(no, &with(false));
        }
        // 46: a product with a sum behind it.
        let joined = call(make, "tertiary.f32").filter(|args| args[0] == "46").map(|args| args[1..].to_vec());
        let plain = || ["fadd", "fsub", "fmul"].iter().any(|k| make.starts_with(k)).then(|| operands(make)).flatten();
        joined
            .or_else(|| plain().map(|(a, b)| vec![a, b]))
            .is_some_and(|of| of.iter().all(|v| self.finite(v, known)))
    }

    /// Whether `value` being `is` means that one of `of` is not zero, and no other number has a say.
    fn nonzero(&self, value: &'a str, is: bool, of: &mut Vec<&'a str>) -> bool {
        let make = self.make(value);
        let Some((a, b)) = operands(make) else { return false };
        if make.starts_with(if is { "or i1 " } else { "and i1 " }) {
            return self.nonzero(a, is, of) && self.nonzero(b, is, of);
        }
        if make.starts_with("fcmp ") && b.starts_with("0.0") {
            of.push(a);
            return make.contains(if is { " une " } else { " oeq " });
        }
        let kind = if is { "icmp ne i32 " } else { "icmp eq i32 " };
        make.starts_with(kind) && b == "0" && self.bits_of(a, false, of)
    }

    /// Whether `value` is made by `or` of floats' bits without their signs.
    fn bits_of(&self, value: &'a str, bare: bool, of: &mut Vec<&'a str>) -> bool {
        let make = self.make(value);
        if let Some(v) = make.strip_prefix("bitcast float ").filter(|_| bare) {
            of.push(word(v));
            return true;
        }
        match operands(make) {
            Some((a, b)) if make.starts_with("or i32 ") => self.bits_of(a, bare, of) && self.bits_of(b, bare, of),
            Some((a, "2147483647")) if make.starts_with("and i32 ") => self.bits_of(a, true, of),
            _ => false,
        }
    }
}

impl Guards {
    /// From the listing of a compiled program.
    pub fn read(listing: &str) -> Result<Self, String> {
        let program = Listing::read(listing)?;
        let mut guards = Self { rays: Vec::new(), walks: Vec::new(), others: Vec::new(), aborts: 0 };
        for (at, block) in program.blocks.iter().enumerate() {
            guards.aborts += block.lines.iter().filter(|line| line.contains("@dx.op.rayQuery_Abort(")).count();
            for ray in block.lines.iter().filter_map(|line| call(line, "rayQuery_TraceRayInline")) {
                // (the query, the structure, flags, mask, the origin, the least length, the direction, the length)
                let (known, direction, length) = (program.known(at), &ray[9..12], ray[12]);
                let numbers = [&ray[5..8], direction].concat();
                guards.rays.push([
                    numbers.iter().all(|v| program.finite(v, &known)),
                    numbers.iter().all(|v| program.ordered(v, &known)),
                    program.ordered(length, &known),
                    known.iter().any(|k| matches!(k, Known::SomeNonzero(of) if of.iter().all(|v| direction.contains(v)))),
                ]);
            }
        }
        for one in program.loops() {
            let stop = program.stop(&one).ok_or_else(|| {
                let first = program.blocks[one.0].lines.iter().find(|line| !line.contains(" = phi "));
                format!("a loop without a count that ends it, at `{}`", first.copied().unwrap_or_default())
            })?;
            let mut lines = program.blocks.iter().zip(&one.2).filter(|b| *b.1).flat_map(|b| &b.0.lines);
            let walks = lines.any(|line| line.contains("@dx.op.rayQuery_Proceed."));
            if walks { &mut guards.walks } else { &mut guards.others }.push(stop);
        }
        Ok(guards)
    }

    /// Whether this program, a tight form, keeps what `today`'s with the same switches has.
    pub fn keep(&self, today: &Self) -> Result<(), String> {
        let has = |g: &Self| format!("{} rays and {} walks ended by hand", g.rays.len(), g.aborts);
        if self.rays.len() != today.rays.len() || self.aborts < today.aborts {
            return Err(format!("{}, today's {}", has(self), has(today)));
        }
        for (i, what) in ASKED.iter().enumerate() {
            if today.rays.iter().all(|ray| ray[i])
                && let Some(at) = self.rays.iter().position(|ray| !ray[i])
            {
                return Err(format!("ray {} is traced without a question for {what}, each of today's has it", at + 1));
            }
        }
        for (here, there, what) in [(&self.walks, &today.walks, "walk of a ray"), (&self.others, &today.others, "loop")] {
            let most = |stops: &[Stop]| stops.iter().map(|stop| stop.unwrap_or(u64::MAX)).max().unwrap_or(0);
            let said = |most: u64| if most == u64::MAX { "as many turns as the title says".into() } else { format!("{most} turns") };
            if most(here) > most(there) {
                return Err(format!("a {what} may take {}, today's {}", said(most(here)), said(most(there))));
            }
        }
        Ok(())
    }
}
