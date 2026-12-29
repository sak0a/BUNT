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
    }

    impl Env {
        pub fn with(mut self, name: &str, v: Val) -> Self {
            self.vars.insert(name.to_owned(), v);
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
            match (t.as_str(), &args[..]) {
                ("WaveGetLaneIndex", []) => U(self.env.lane),
                ("uint", &[a]) => U(a.uint()),
                ("float", &[a]) => F(a.float()),
                ("asuint", &[F(a)]) => U(a.to_bits()),
                ("asfloat", &[U(a)]) => F(f32::from_bits(a)),
                ("asuint", &[a @ U(_)]) | ("asfloat", &[a @ F(_)]) => a,
                ("sqrt", &[a]) => F(a.float().sqrt()),
                ("mad", &[a, b, c]) => F(a.float().mul_add(b.float(), c.float())),
                ("min", &[U(a), U(b)]) => U(a.min(b)),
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
