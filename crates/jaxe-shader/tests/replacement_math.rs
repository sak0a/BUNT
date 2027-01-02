//! Evaluates the expressions of the replacement shaders as they are written in `shaders/replace`,
//! lane by lane, and compares them with what the title's code gives. Nothing here restates a
//! shader's formula: a changed line is evaluated as changed.
use std::collections::HashMap;

/// The small part of HLSL the tested lines use: scalars, C operators and a few intrinsics.
mod hlsl {
    use super::HashMap;

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum Val {
        U(u32),
        F(f32),
        B(bool),
    }
    use Val::{B, F, U};

    impl Val {
        pub fn uint(self) -> u32 {
            match self {
                U(x) => x,
                F(x) => x as u32, // DXIL saturates, and gives 0 for NaN
                B(x) => u32::from(x),
            }
        }
        pub fn float(self) -> f32 {
            match self {
                U(x) => x as f32,
                F(x) => x,
                B(x) => f32::from(u8::from(x)),
            }
        }
        pub fn truth(self) -> bool {
            match self {
                U(x) => x != 0,
                F(x) => x != 0.0,
                B(x) => x,
            }
        }
    }

    /// Values by name; a member (`v.xyz`) is a name of its own.
    #[derive(Default, Clone)]
    pub struct Env {
        pub lane: u32,
        pub vars: HashMap<String, Val>,
        /// A shader's own functions of one line: parameters and what is returned.
        pub functions: HashMap<String, (Vec<String>, String)>,
    }

    impl Env {
        pub fn with(mut self, name: &str, v: Val) -> Self {
            self.vars.insert(name.to_owned(), v);
            self
        }

        /// With the functions of `src` that are one `return` on one line.
        pub fn with_functions(mut self, src: &str) -> Self {
            for line in src.lines().filter(|l| l.starts_with("float") || l.starts_with("uint")) {
                let Some((head, body)) = line.split_once(") { return ") else { continue };
                let Some((name, params)) = head.split_once('(') else { continue };
                let params = params.split(", ").map(|p| p.rsplit(' ').next().unwrap().to_owned()).collect();
                let name = name.rsplit(' ').next().unwrap().to_owned();
                self.functions.insert(name, (params, body.split(';').next().unwrap().to_owned()));
            }
            self
        }

        /// Runs the assignments to `names` among `lines`, in their order.
        pub fn run<'a>(&mut self, lines: impl Iterator<Item = &'a str>, names: &[&str]) {
            for line in lines {
                if let Some((name, expr)) = assignment(line)
                    && names.contains(&name)
                {
                    let v = self.eval(expr);
                    self.vars.insert(name.to_owned(), v);
                }
            }
        }

        pub fn eval(&self, expr: &str) -> Val {
            let mut p = Parser { env: self, toks: tokens(expr), at: 0 };
            let v = p.choice();
            assert_eq!(p.at, p.toks.len(), "{expr}: {:?}", &p.toks[p.at..]);
            v
        }
    }

    /// `[precise] [const] [type] name = expr;` as (name, expr).
    pub fn assignment(line: &str) -> Option<(&str, &str)> {
        let (left, right) = line.trim().split_once(" = ")?;
        let right = right.split(';').next()?;
        let name = left.trim_end().rsplit(' ').next()?;
        (name.chars().all(|c| c.is_alphanumeric() || c == '_')).then_some((name, right))
    }

    fn tokens(s: &str) -> Vec<String> {
        let c: Vec<char> = s.chars().collect();
        let (mut out, mut i) = (Vec::new(), 0);
        while i < c.len() {
            let start = i;
            if c[i].is_whitespace() {
                i += 1;
                continue;
            } else if c[i].is_ascii_digit() {
                while i < c.len()
                    && (c[i].is_alphanumeric() || c[i] == '.' || (matches!(c[i], '-' | '+') && c[i - 1] == 'e'))
                {
                    i += 1;
                }
            } else if c[i].is_alphabetic() || c[i] == '_' {
                while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | '.')) {
                    i += 1;
                }
            } else {
                let two: String = c[i..(i + 2).min(c.len())].iter().collect();
                let ops = ["&&", "||", "==", "!=", "<=", ">=", "<<", ">>"];
                i += if ops.contains(&two.as_str()) { 2 } else { 1 };
            }
            out.push(c[start..i].iter().collect());
        }
        out
    }

    struct Parser<'a> {
        env: &'a Env,
        toks: Vec<String>,
        at: usize,
    }

    /// C's binary operators, the loosest first.
    const LEVELS: &[&[&str]] = &[
        &["||"],
        &["&&"],
        &["|"],
        &["^"],
        &["&"],
        &["==", "!="],
        &["<", ">", "<=", ">="],
        &["<<", ">>"],
        &["+", "-"],
        &["*", "/"],
    ];

    impl Parser<'_> {
        fn peek(&self) -> &str {
            self.toks.get(self.at).map_or("", String::as_str)
        }
        fn take(&mut self) -> String {
            self.at += 1;
            self.toks[self.at - 1].clone()
        }
        fn expect(&mut self, t: &str) {
            assert_eq!(self.take(), t, "{:?}", self.toks);
        }
        /// Both sides of `?:` are evaluated, as HLSL does.
        fn choice(&mut self) -> Val {
            let c = self.binary(0);
            if self.peek() != "?" {
                return c;
            }
            self.expect("?");
            let a = self.choice();
            self.expect(":");
            let b = self.choice();
            if c.truth() { a } else { b }
        }
        fn binary(&mut self, level: usize) -> Val {
            if level == LEVELS.len() {
                return self.unary();
            }
            let mut a = self.binary(level + 1);
            while LEVELS[level].contains(&self.peek()) {
                let op = self.take();
                let b = self.binary(level + 1);
                a = apply(&op, a, b);
            }
            a
        }
        fn unary(&mut self) -> Val {
            match self.peek() {
                "-" => {
                    self.at += 1;
                    F(-self.unary().float())
                }
                "!" => {
                    self.at += 1;
                    B(!self.unary().truth())
                }
                _ => self.primary(),
            }
        }
        fn primary(&mut self) -> Val {
            let t = self.take();
            if t == "(" {
                let v = self.choice();
                self.expect(")");
                return v;
            }
            if t.starts_with(|c: char| c.is_ascii_digit()) {
                return number(&t);
            }
            if self.peek() != "(" {
                return *self.env.vars.get(&t).unwrap_or_else(|| panic!("{t} has no value"));
            }
            self.expect("(");
            let mut args = Vec::new();
            while self.peek() != ")" {
                args.push(self.choice());
                if self.peek() == "," {
                    self.at += 1;
                }
            }
            self.expect(")");
            if let Some((params, body)) = self.env.functions.get(&t) {
                assert_eq!(params.len(), args.len(), "{t}");
                let vars = params.iter().cloned().zip(args).collect();
                return Env { lane: self.env.lane, vars, functions: self.env.functions.clone() }.eval(body);
            }
            match (t.as_str(), &args[..]) {
                ("WaveGetLaneIndex", []) => U(self.env.lane),
                ("exp2", &[a]) => F(a.float().exp2()),
                ("log2", &[a]) => F(a.float().log2()),
                ("saturate", &[a]) => F(a.float().clamp(0.0, 1.0)),
                ("select", &[c, a, b]) => if c.truth() { a } else { b },
                ("lerp", &[a, b, t]) => F(a.float() + t.float() * (b.float() - a.float())),
                // Of vectors with one part.
                ("length", &[a]) => F(a.float().abs()),
                ("dot", &[a, b]) => F(a.float() * b.float()),
                ("cross", &[_, _]) => F(0.0),
                ("normalize", &[a]) => F(a.float() * (1.0 / (a.float() * a.float()).sqrt())),
                ("uint", &[a]) => U(a.uint()),
                ("float", &[a]) => F(a.float()),
                ("asuint", &[F(a)]) => U(a.to_bits()),
                ("asfloat", &[U(a)]) => F(f32::from_bits(a)),
                ("asuint", &[a @ U(_)]) | ("asfloat", &[a @ F(_)]) => a,
                ("sqrt", &[a]) => F(a.float().sqrt()),
                ("mad", &[a, b, c]) => F(a.float().mul_add(b.float(), c.float())),
                ("min", &[U(a), U(b)]) => U(a.min(b)),
                ("max", &[U(a), U(b)]) => U(a.max(b)),
                ("and", &[B(a), B(b)]) => B(a && b),
                _ => panic!("{t}({args:?}) is not known here"),
            }
        }
    }

    fn number(t: &str) -> Val {
        if let Some(hex) = t.strip_prefix("0x") {
            return U(u32::from_str_radix(hex.trim_end_matches('u'), 16).unwrap());
        }
        if t.contains('.') || t.contains('e') {
            return F(t.trim_end_matches(['f', 'h']).parse().unwrap());
        }
        U(t.trim_end_matches('u').parse().unwrap())
    }

    fn apply(op: &str, a: Val, b: Val) -> Val {
        if matches!(op, "&&" | "||") {
            return B(if op == "&&" { a.truth() && b.truth() } else { a.truth() || b.truth() });
        }
        if matches!(a, F(_)) || matches!(b, F(_)) {
            let (a, b) = (a.float(), b.float());
            return match op {
                "+" => F(a + b),
                "-" => F(a - b),
                "*" => F(a * b),
                "/" => F(a / b),
                "==" => B(a == b),
                "!=" => B(a != b),
                "<" => B(a < b),
                ">" => B(a > b),
                "<=" => B(a <= b),
                ">=" => B(a >= b),
                _ => panic!("{op} of floats"),
            };
        }
        let (a, b) = (a.uint(), b.uint());
        match op {
            "+" => U(a.wrapping_add(b)),
            "-" => U(a.wrapping_sub(b)),
            "*" => U(a.wrapping_mul(b)),
            "/" => U(a / b),
            "|" => U(a | b),
            "^" => U(a ^ b),
            "&" => U(a & b),
            "<<" => U(a << (b & 31)), // a shift takes the count's low five bits
            ">>" => U(a >> (b & 31)),
            "==" => B(a == b),
            "!=" => B(a != b),
            "<" => B(a < b),
            ">" => B(a > b),
            "<=" => B(a <= b),
            ">=" => B(a >= b),
            _ => panic!("{op} of integers"),
        }
    }
}

use hlsl::{Env, Val};

fn source(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    std::fs::read_to_string(dir.join(format!("{name}.compute.hlsl"))).unwrap()
}

/// The lines of `src` that are compiled with the names in `defined`.
fn variant(src: &str, defined: &[&str]) -> String {
    // Of each condition around a line: whether it holds.
    let (mut around, mut out) = (Vec::new(), String::new());
    for line in src.lines() {
        let mut words = line.trim().trim_start_matches('#').split_whitespace();
        let is = |word: Option<&str>| word.is_some_and(|w| defined.contains(&w));
        match (line.trim().starts_with('#'), words.next()) {
            (true, Some("ifdef")) => around.push(is(words.next())),
            (true, Some("ifndef")) => around.push(!is(words.next())),
            // (What no test here asks for is taken as not compiled.)
            (true, Some("if")) => around.push(false),
            (true, Some("else")) => {
                let last = around.last_mut().unwrap();
                *last = !*last;
            }
            (true, Some("endif")) => _ = around.pop().unwrap(),
            _ if around.iter().all(|&holds| holds) => {
                out.push_str(line);
                out.push('\n');
            }
            _ => {}
        }
    }
    assert!(around.is_empty());
    out
}

#[test]
fn a_variant_has_the_lines_of_its_names_only() {
    let src = "a\n#ifdef X\nb\n  #ifndef Y\nc\n  #else\nd\n  #endif\n#else\ne\n#endif\nf";
    for (names, want) in [(&[][..], "a e f"), (&["X"], "a b c f"), (&["X", "Y"], "a b d f"), (&["Y"], "a e f")] {
        assert_eq!(variant(src, names).lines().collect::<Vec<_>>().join(" "), want, "{names:?}");
    }
}

#[test]
fn the_evaluator_follows_hlsl() {
    let env = Env { lane: 7, ..Env::default() }.with("v.xy", Val::F(0.5)).with("n", Val::U(9));
    for (text, want) in [
        ("1u | 2u & 3u << 1u", Val::U(3)),
        ("(WaveGetLaneIndex() < 32u) ? 128u : 0u", Val::U(128)),
        ("((128u >> (WaveGetLaneIndex() & 31u)) & 1u) != 0u", Val::B(true)),
        ("uint(3.0f * 5592407.0f)", Val::U(16_777_220)),
        ("3u * uint(5592407.0f)", Val::U(16_777_221)),
        ("(v.xy * v.xy) * (2.0f - v.xy)", Val::F(0.375)),
        ("min(n - 1u, 4u)", Val::U(4)),
        ("asfloat(0x3f800000u) == 1.0f && !(n == 0u)", Val::B(true)),
        ("1.0f - -1.0e-0f * 2.0f", Val::F(3.0)),
    ] {
        assert_eq!(env.eval(text), want, "{text}");
    }
    let mut env = Env::default();
    env.run("precise float a = 4.0f;\n a = sqrt(a); // again\nuint b = a;".lines(), &["a"]);
    assert_eq!(env.vars.len(), 1);
    assert_eq!(env.vars["a"], Val::F(2.0));
}

/// The resolves of the sun's shadow keep a pixel class in one number for the whole wave: the class
/// the lanes of one pass share. Its bit 7 says that a second depth, 1440 bytes into the table, tells
/// which pixels are its own. The title tests that number three times, each time once for the wave.
/// The first test was turned into a test of each lane's own bit, which only lane 7 can pass.
#[test]
fn sun_shadow_classes_read_the_second_depth_on_every_lane() {
    let mut failures = Vec::new();
    for (hash, class) in [
        ("221925bf9ed4e06e", "_297"),
        ("22f3f0f74693bff9", "_303"),
        ("693d1d787d4a22eb", "_308"),
        ("7ec122fc9eedf367", "_303"),
        ("a41f0b553a07e79d", "_303"),
        ("ffd9788ba9fec033", "_308"),
    ] {
        let src = source(hash);
        let lines: Vec<&str> = src.lines().collect();
        // One number for the wave, not a mask of lanes: the lowest set lane's value, 16 bits of it.
        let made = lines.iter().find_map(|l| hlsl::assignment(l).filter(|a| a.0 == class)).unwrap().1;
        let inner = made.strip_prefix("WaveReadLaneAt(").and_then(|r| r.split(',').next()).unwrap();
        let word = lines.iter().find_map(|l| hlsl::assignment(l).filter(|a| a.0 == inner)).unwrap().1;
        assert!(word.contains("& 65535u"), "{hash}: {inner} = {word}");

        // Each read of the second depth, and the test that leads to it.
        let tests: Vec<(usize, &str)> = (0..lines.len())
            .filter(|&at| lines[at].contains("+ 1440u) >> 5u"))
            .map(|at| {
                let test = lines[..at].iter().rposition(|l| l.trim_start().starts_with("if (")).unwrap();
                let cond = lines[test].trim().strip_prefix("if (").unwrap().strip_suffix(')').unwrap();
                (test, cond)
            })
            .collect();
        assert_eq!(tests.len(), 3, "{hash}");
        for (at, cond) in tests {
            // The lane's number the test may name (`uint _N = WaveGetLaneIndex() & 31u;`).
            let of_lane = lines[..at].iter().rev().find_map(|l| {
                hlsl::assignment(l).filter(|a| a.1 == "WaveGetLaneIndex() & 31u")
            });
            let word_values = (0..16).map(|bit| 1 << bit).chain(0..0x100).chain([0xffff, 0xff7f]);
            let wrong: Vec<(u32, u32)> = word_values
                .flat_map(|word| (0..32).map(move |lane| (word, lane)))
                .filter(|&(word, lane)| {
                    let mut env = Env { lane, ..Env::default() }.with(class, Val::U(word));
                    if let Some((name, expr)) = of_lane {
                        let v = env.eval(expr);
                        env = env.with(name, v);
                    }
                    env.eval(cond).truth() != (word & 128 != 0)
                })
                .collect();
            if !wrong.is_empty() {
                let lanes: std::collections::BTreeSet<u32> = wrong.iter().map(|w| w.1).collect();
                failures.push(format!("{hash}:{}: {} lanes of 32 differ", at + 1, lanes.len()));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The G-buffer keeps the specular colour F as `sqrt(1 - sqrt(1 - F))`. The resolves of decals,
/// here run as they are written, make that value; the deferred light has to read F back from it.
#[test]
fn specular_colour_survives_the_g_buffer() {
    let decode = |name: &str, stored: f32| {
        let src = source(name);
        let mut env = Env::default().with("gbSpec.xyz", Val::F(stored));
        env.run(src.lines(), &["specSq", "baseAlb"]);
        env.vars["baseAlb"].float()
    };
    let mut failures = Vec::new();
    for writer in ["c4183d3cbee28e8e", "e4a9f58e3acfcf7b"] {
        let src = source(writer);
        // (channel, what the resolve calls it, the store's value)
        for (channel, stored) in [("x", "o13"), ("y", "o12"), ("z", "o9")] {
            for f in [0.0, 0.02, 0.04, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0f32] {
                let mut env = Env::default()
                    .with("acc.col.x", Val::F(0.0))
                    .with("acc.col.y", Val::F(0.0))
                    .with("acc.col.z", Val::F(0.0))
                    .with(&format!("acc.col.{channel}"), Val::F(f))
                    .with("acc.a20", Val::F(1.0))
                    .with("r21", Val::F(0.0));
                let names = "k0416 cb_ cr_ cg_ w22 u12 u2 u22 u13 u21 u9b o12 o9 o13";
                let names: Vec<&str> = names.split(' ').collect();
                let from = src.lines().position(|l| l.contains("float k0416 = ")).unwrap();
                env.run(src.lines().skip(from), &names);
                let kept = env.vars[stored].float();
                assert!((kept - (1.0 - (1.0 - f).sqrt()).sqrt()).abs() < 1e-3, "{writer} {channel}");
                for reader in ["fast-cs/f0c91b4d2578f5bf", "lighting-history/f0c91b4d2578f5bf"] {
                    let read = decode(reader, kept);
                    if (read - f).abs() > 1e-3 {
                        failures.push(format!("{reader}: {f} from {writer}.{channel} reads {read:.4}"));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{} of 108:\n{}", failures.len(), failures.join("\n"));
}

/// (hash, the pixel's index as a float, the first dword of its ray record)
const RAY_RECORDS: [(&str, &str, &str); 12] = [
    ("0873f80dd84a3c5c", "_552", "_772"),
    ("08e50a381bf0a55d", "_17992", "_17997"),
    ("0fa0a1fcb90a8d21", "_18160", "_18165"),
    ("381ef16494cc782d", "_37178", "_37183"),
    ("41d9434155880e8a", "_15279", "_15284"),
    ("47c46db387f30d7e", "_5377", "_5387"),
    ("51ada146938b49a2", "_548", "_768"),
    ("645f920002a6a43f", "_4496", "_4515"),
    ("6d7fe7745ab9c6d8", "_29043", "_29048"),
    ("8e5d070d8d4793ea", "_37020", "_37025"),
    ("be1e7049f0bd75d0", "_4506", "_4525"),
    ("c44697c4f620d86e", "_4506", "_4525"),
];

/// The final gathers of bounced light and the reflections' ray hits raise to a power and bring vectors to
/// length 1 with the title's multiply, which gives 0 for 0 times anything: a power of 0 is 1, of 0 too, and
/// a zero vector stays zero. `exp2(p * log2(x))` and `normalize(v)` are NaN there on the host, and one NaN
/// goes from pixel to pixel through the history.
#[test]
fn zero_to_the_power_of_zero_is_one_and_a_zero_vector_stays_zero() {
    let times = |a: f32, b: f32| if a == 0.0 || b == 0.0 { 0.0 } else { a * b };
    let power = |x: f32, p: f32| times(p, x.log2()).exp2();
    let gather = [("aoFinal", "bentLen", "pExp"), ("hTerm", "worldPos.z", "skyExp"), ("aoScale", "bentDotN", "aoExp")];
    let mut failures = Vec::new();
    let rt_off = &["JAXE_RT_OFF_INDIRECT"][..];
    for (name, names, powers, vectors) in [
        ("finalgather/2dc364df5d3278b8", &[][..], &gather[..], &["bentVec", "bentUnit"][..]),
        ("fast-cs/2dc364df5d3278b8", &[], &gather, &["bentVec", "bentUnit"]),
        ("finalgather/940c2635dc1312f4", &[], &gather, &["bentVec", "bentUnit"]),
        ("fast-cs/940c2635dc1312f4", &[], &gather, &["bentVec", "bentUnit"]),
        ("fast-cs/f0c91b4d2578f5bf", &[], &[("rPow", "dir2", "cb80.z")], &["eyeT", "eyeB"]),
        // (With ray tracing off the directions come from its own functions.)
        ("finalgather/2dc364df5d3278b8", rt_off, &gather, &[]),
        ("finalgather/940c2635dc1312f4", rt_off, &gather, &[]),
    ] {
        let src = variant(&source(name), names);
        let line = |of: &str| {
            let of_it = |e: &&str| e.contains("log2") || e.contains("pow_") || e.contains("normalize") || of == "bentUnit";
            let made = src.lines().filter_map(hlsl::assignment).filter(|a| a.0 == of).map(|a| a.1).filter(of_it);
            let [line] = made.collect::<Vec<_>>()[..] else { panic!("{name}: {of} is not made once") };
            line
        };
        let env = |vars: &[(&str, f32)]| {
            vars.iter().fold(Env::default().with_functions(&src), |env, &(n, v)| env.with(n, Val::F(v)))
        };
        // (each line's other numbers leave the base as it is given)
        let same = [("cbMain432.x", 1.0), ("cbMain432.y", 0.0), ("cb80.x", 1.0)];
        for &(of, base, exponent) in powers {
            for x in [0.0f32, 0.25, 1.0] {
                for p in [0.0f32, 0.5, 2.0] {
                    let got = env(&same).with(base, Val::F(x)).with(exponent, Val::F(p)).eval(line(of)).float();
                    if got.to_bits() != power(x, p).to_bits() {
                        failures.push(format!("{name}: {of} of {x} to {p} is {got}, not {}", power(x, p)));
                    }
                }
            }
        }
        for &of in vectors {
            for (zero, vars) in [
                (true, [("bnAvg", 0.0f32), ("bnLenAvg", 0.0), ("bentVec", 0.0), ("aoFinal", 0.0), ("eye0", 1.0), ("eye1", 1.0)]),
                (false, [("bnAvg", 0.5), ("bnLenAvg", 0.5), ("bentVec", 0.5), ("aoFinal", 0.5), ("eye0", 1.0), ("eye1", 0.0)]),
            ] {
                let got = env(&vars).eval(line(of)).float();
                // (a vector of one part crosses to zero)
                let want = match of {
                    _ if zero || of == "eyeB" => 0.0,
                    "bentVec" => 0.5,
                    _ => 1.0,
                };
                if got.to_bits() != f32::to_bits(want) {
                    failures.push(format!("{name}: {of} is {got}, not {want}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}:\n{}", failures.len(), failures.join("\n"));
}

/// The probes' light over time stores a place's specular light only where the place has some, and says by the sign of the
/// depth it stores whether it has. What its target holds elsewhere is an older frame's or foreign, so a tap of last frame
/// that has none must not count, the rest must add up to one, and where all four have some no bit may change.
#[test]
fn specular_history_leaves_out_a_tap_that_wrote_none() {
    let mut failures = Vec::new();
    for name in ["fast-cs/34fb51b8a0312e82", "tight/34fb51b8a0312e82"] {
        let src = source(name);
        let line = |of: &str| src.lines().filter_map(hlsl::assignment).find(|a| a.0 == of && a.1 != "false").map(|a| a.1);
        let stored = src.lines().find_map(|l| l.trim().strip_prefix("outLinearDepth[pix] = ")?.strip_suffix(".xxxx;").filter(|e| e.contains("hasSpec")));
        let stored = stored.unwrap();
        let depth = |has: bool| Env::default().with("hasSpec", Val::B(has)).with("linearZ", Val::F(7.5)).eval(stored);
        let read = line("prevSpec").unwrap();
        let (Some(had), Some(weight), Some(sum)) = (line("prevHadSpec"), line("specW"), line("specWSum")) else {
            failures.push(format!("{name}: every tap counts: {read}"));
            continue;
        };
        let scale = src.lines().find_map(|l| l.trim().strip_prefix("specW *= ")?.strip_suffix(';')).unwrap();
        let moved = "any(specW != reprojW)";
        assert!(scale.contains(moved) && read.starts_with("weighted_gather_rgb(specW, "), "{name}: {scale}, {read}");
        let scale = scale.replace(moved, "moved");
        for weights in [[0.1f32, 0.2, 0.3, 0.4], [0.7, 0.3, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0; 4]] {
            for mask in 0..16 {
                let has = |tap: usize| mask >> tap & 1 != 0;
                let taps: [f32; 4] = std::array::from_fn(|tap| {
                    let had = Env::default().with("gPrevDepth", depth(has(tap))).eval(had);
                    Env::default().with("prevHadSpec", had).with("reprojW", Val::F(weights[tap])).eval(weight).float()
                });
                let env = ["x", "y", "z", "w"].iter().zip(taps).fold(Env::default(), |env, (n, v)| env.with(&format!("specW.{n}"), Val::F(v)));
                let sum = env.eval(sum).float();
                let scale = Env::default().with("specWSum", Val::F(sum)).with("moved", Val::B(taps != weights)).eval(&scale).float();
                let left = (0..4).filter(|&tap| has(tap) && weights[tap] > 0.0).count();
                let all = (0..4).all(|tap| has(tap) || weights[tap] == 0.0);
                let right = if left == 0 {
                    sum == 0.0 // and then nothing of last frame is taken
                } else if all {
                    taps.map(|w| (w * scale).to_bits()) == weights.map(f32::to_bits)
                } else {
                    (0..4).all(|tap| has(tap) || taps[tap] == 0.0) && (taps.iter().map(|w| w * scale).sum::<f32>() - 1.0).abs() < 1e-6
                };
                if !right {
                    failures.push(format!("{name}: {weights:?} with light in {mask:04b}: {taps:?} times {scale}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}:\n{}", failures.len(), failures.join("\n"));
}

/// Whether `expr` is `mad(width, y, x)` with both coordinates integers turned into floats.
fn pixel_index<'a>(expr: &str, of: impl Fn(&str) -> Option<&'a str>) -> bool {
    let Some(args) = expr.strip_prefix("mad(").and_then(|e| e.strip_suffix(')')) else { return false };
    let coordinate = |a: &str| a.starts_with("float(_") || of(a).is_some_and(|e| e.starts_with("float(_"));
    let last: Vec<&str> = args.rsplitn(3, ", ").collect();
    last.len() == 3 && coordinate(last[0]) && coordinate(last[1])
}

/// The last index whose three dwords the title's float product still gives exactly.
const LAST_EXACT: u32 = 5_592_406;

/// The rays of a pixel leave three dwords from `3 * index` on. The title multiplies the index as a
/// float, which rounds past 2^24: from index 5,592,407 (3840x2160: line 1456 of 2160) every odd
/// pixel's record then lies a dword early or late, over a part of its neighbour's.
#[test]
fn ray_records_stay_apart_past_two_to_the_24() {
    let mut failures = Vec::new();
    for (hash, index, record) in RAY_RECORDS {
        let src = source(hash);
        // The lines a record's place is made of: its own and, where there is one, a product's.
        let made: Vec<(&str, &str)> = src.lines().filter_map(hlsl::assignment).collect();
        let of = |name: &str| made.iter().find(|a| a.0 == name).unwrap().1;
        assert!(pixel_index(of(index), |v| made.iter().find(|a| a.0 == v).map(|a| a.1)), "{hash}");
        let product = made.iter().find(|a| a.1 == format!("3.0f * {index}")).map_or("", |a| a.0);
        let first = |i: u32| {
            assert_eq!(i as f32 as u32, i, "the index is exact");
            let mut env = Env::default().with(index, Val::F(i as f32));
            if !product.is_empty() {
                env = env.clone().with(product, env.eval(of(product)));
            }
            env.eval(of(record)).uint()
        };
        let pixels = 3840 * 2160;
        let near = LAST_EXACT - 300..LAST_EXACT + 300;
        let all = (0..300).chain((300..pixels).step_by(9973)).chain(near).chain(pixels - 300..pixels);
        let mut wrong: Vec<(u32, u32)> = Vec::new();
        for i in all {
            let got = first(i);
            if i <= LAST_EXACT {
                // Up to the limit it is what the title's arithmetic gives, bit for bit.
                assert_eq!(got, (3.0f32 * i as f32) as u32, "{hash} {i}");
                assert_eq!(got, 3 * i, "{hash} {i}");
            } else if got != 3 * i {
                wrong.push((i, got));
            }
        }
        if let Some((i, got)) = wrong.iter().min() {
            let n = wrong.len();
            failures.push(format!("{hash}: {n} pixels, the first {i}: at {got}, not {}", 3 * i));
        }
    }
    assert!(failures.is_empty(), "{} of 12:\n{}", failures.len(), failures.join("\n"));
}

/// No replacement is left that numbers records by a float product, and none is missing above.
#[test]
fn every_replacement_that_numbers_ray_records_is_listed() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let Some(hash) = path.to_str().unwrap().strip_suffix(".compute.hlsl") else { continue };
        let hash = hash.rsplit(['/', '\\']).next().unwrap().to_owned();
        let src = std::fs::read_to_string(&path).unwrap();
        let made: HashMap<&str, &str> = src.lines().filter_map(hlsl::assignment).collect();
        let index = |v: &str| made.get(v).is_some_and(|e| pixel_index(e, |v| made.get(v).copied()));
        for expr in made.values() {
            let whole = expr.split("3u * uint(").nth(1).and_then(|r| r.split(')').next());
            let float = expr.strip_prefix("3.0f * ");
            if whole.is_some_and(index) || float.is_some_and(index) {
                found.push(hash.clone());
            }
        }
    }
    found.sort();
    assert_eq!(found, RAY_RECORDS.map(|r| r.0));
}

/// Programs without a replacement are translated from the title's code and share the same records.
/// Their translator rule counts in whole numbers too, for the programs its list names. Either
/// change without the other puts writers and readers a dword apart past the limit.
#[test]
fn translated_programs_number_ray_records_as_the_replacements_do() {
    let list = concat!(env!("CARGO_MANIFEST_DIR"), "/src/emit/by_hash/whole_places.rs");
    let list = std::fs::read_to_string(list)
        .expect("the translator half (whole ray record places) has to land with these shaders");
    let list = list.replace('_', "");
    for (hash, ..) in RAY_RECORDS {
        assert!(list.contains(&format!("0x{hash}")), "{hash} is not in the translator's list");
        let src = source(hash);
        assert!(src.contains("3u * uint(_"), "{hash} multiplies its index as a float");
    }
}

/// `JAXE_RAY_SOUND`: the check put before each replacement that traces, on the rays the
/// translator's own check is tested with (`emit/rayquery.rs`).
#[test]
fn the_ray_check_of_the_replacements_takes_only_rays_that_go_somewhere() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    let text = std::fs::read_to_string(dir.join("ray_sound.hlsli")).unwrap();
    let body = text.split_once("bool ray_is_sound(RayDesc ray)").unwrap().1.split_once("return sound;").unwrap().0;
    let sound = |origin: [f32; 3], direction: [f32; 3]| {
        let mut env = Env::default();
        for (of, v) in [("Origin", origin), ("Direction", direction)] {
            for (c, x) in ["x", "y", "z"].iter().zip(v) {
                env = env.with(&format!("ray.{of}.{c}"), Val::F(x));
            }
        }
        env.run(body.lines(), &["ox", "oy", "oz", "dx", "dy", "dz", "most", "size", "sound"]);
        env.vars["sound"].truth()
    };
    let (at, up) = ([1.0, -2.0, 300.0], [0.0, 0.6, -0.8]);
    for (o, d) in [
        (at, up),
        ([0.0, -0.0, 0.0], [0.0, -0.0, 1.0]),
        ([f32::MAX, f32::MIN, 1e-45], [-1.0, 0.0, 0.0]),
        (at, [0.0, f32::MIN_POSITIVE, 0.0]),
    ] {
        assert!(sound(o, d), "{o:?} {d:?}");
    }
    for bad in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN] {
        for k in 0..3 {
            let with = |mut v: [f32; 3]| {
                v[k] = bad;
                v
            };
            assert!(!sound(with(at), up) && !sound(at, with(up)), "{bad} at {k}");
        }
    }
    for nowhere in [[0.0; 3], [-0.0, 0.0, -0.0], [1e-45, -1e-40, 0.0]] {
        assert!(!sound(at, nowhere), "{nowhere:?}");
    }
}

/// The rays' bins (CS_GenerateRayBinOffsets) get no more rays together than their cell has, whatever the eight counts
/// and the stride are, and the title's own counts stay as they are.
#[test]
fn a_cells_ray_bins_take_no_more_rays_than_the_cell_has() {
    let text = source("shader-work/2809db6c31de483d");
    const CELLS: u32 = 15 * 17;
    let taken = |stride: u32, counts: [u32; 8]| {
        let mut env = Env::default()
            .with("stride", Val::U(stride))
            .with("dims.x", Val::U(15))
            .with("dims.y", Val::U(17))
            .with("running", Val::U(0));
        env.run(text.lines(), &["share", "most_rays"]);
        let line = text.lines().find(|l| l.trim().starts_with("uint c = ")).unwrap().replace("asuint(srv_counts[idx_base + j].x)", "memory");
        counts.map(|count| {
            env.vars.insert("memory".into(), Val::U(count));
            env.run([line.as_str()].into_iter(), &["c"]);
            let (c, running) = (env.vars["c"].uint(), env.vars["running"].uint());
            env.vars.insert("running".into(), Val::U(running + c));
            c
        })
    };
    for stride in [1, 2, 4, 16] {
        let all = stride << 15;
        for own in [[0; 8], [all, 0, 0, 0, 0, 0, 0, 0], [all / 8; 8], [1, 0, 33, all - 64, 30, 0, 0, 0]] {
            assert_eq!(taken(stride, own), own, "stride {stride}");
        }
    }
    for stride in [0, 1, 4, 4096 / CELLS, 4096 / CELLS + 1, 4096, u32::MAX] {
        for foreign in [[u32::MAX; 8], [1.0f32.to_bits(); 8], [0, 0, 0, 0, 0, 0, 0, 1 << 31], [1 << 27; 8]] {
            let rays: u32 = taken(stride, foreign).iter().sum();
            assert!(rays <= (1 << 27) / CELLS, "stride {stride}: {rays} rays");
        }
    }
}

/// A loop whose end comes from memory has to end when that memory is not the title's (a load that gives the last world
/// back): a text here does not go through the translator, which stops every loop after 4,096 passes.
#[test]
fn a_number_from_memory_ends_no_loop_later_than_the_titles_own_can() {
    let ends = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace/memory_ends.hlsli"),
    )
    .unwrap()
    .replace("\n{\n    return ", " { return ");
    const LIGHT: u32 = 12 * 32 - 1;
    // The file, what ends the loop, where it is read, how often that stands there, and the most the title can have.
    for (file, name, memory, times, most) in [
        ("2561af9577c47289", "_10871", "max(meet[MEET_BINS + 1u], meet[MEET_BINS + 7u])", 1, LIGHT),
        ("6871d6e4b3ac9a10", "mx", "mm.y", 1, LIGHT),
        ("926c46bab3b86bd6", "mx", "mm.y", 1, LIGHT),
        ("a10179ab7eda0dc3", "mx", "mm.y", 1, LIGHT),
        ("07fb4c723c4241ed", "n", "vols.Load(vs)", 1, 4096),
        ("d72397c79be4bd1a", "n", "vols.Load(vs)", 1, 4096),
        ("d3c330847c597f3c", "count", "records.Load(rs)", 2, 4096),
        ("ecbdc68c0c21db6f", "count", "records.Load(rs)", 2, 4096),
        ("1aa247ed3653b616", "slices", "raw_u(grid, 0x514u)", 1, 4096),
        ("a1bf269d5b19f025", "n", "counts.Load((min(at < shift ? off : at, MAX_BYTE) >> 2u) << 2u)", 1, 4096 * 256),
        ("fast-cs/b1317a69b11072be", "count", "asuint(bufCount[min(count_idx, MAX_ELEMENT)].x)", 1, 4096 * 256),
        ("fast-cs/0aa7934094794dbf", "header.w", "header.w", 1, 4096),
        ("fast-cs/0aa7934094794dbf", "operations", "program[table + pc++]", 1, 4096),
        ("by-hand/5cf00dc39042edaf", "planes", "w2.y >> 24", 1, 11),
    ] {
        let text = source(file);
        let stated = |name: &str| {
            let mut lines = text.lines().chain(ends.lines());
            let number = lines.find_map(|l| l.strip_prefix(&format!("static const uint {name} = "))?.split(';').next());
            number.map_or(Val::U(0), |number| Env::default().eval(number))
        };
        let read: Vec<&str> = text
            .split(&format!(" {name} = "))
            .skip(1)
            .filter_map(|after| after.split(';').next().filter(|expr| expr.contains(memory)))
            .collect();
        assert_eq!(read.len(), times, "{file}: {name} from {memory}");
        for expr in read {
            let end = |number: u32| {
                Env::default()
                    .with_functions(&ends)
                    .with("LAST_LIGHT", stated("LAST_LIGHT"))
                    .with("MOST_PLANES", stated("MOST_PLANES"))
                    .with("memory", Val::U(number))
                    .eval(&expr.replace(memory, "memory"))
                    .uint()
            };
            for own in [0, 1, 11, 31, 32, 255, LIGHT, most - 1, most].into_iter().filter(|&n| n <= most) {
                assert_eq!(end(own), own, "{file}: {name} of the title's own");
            }
            for foreign in [most + 1, 1 << 27, 1.0f32.to_bits(), (-1.0f32).to_bits(), u32::MAX - 1, u32::MAX] {
                assert!(end(foreign) <= most, "{file}: {name} of {foreign:#x} is {}", end(foreign));
            }
        }
    }
}
