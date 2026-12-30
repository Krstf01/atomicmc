//! Formulas: numbers, variables, functions, assignments, `if`, `while`, `for`, `return`, `break` and `continue`, much
//! like in Java.

use crate::noise;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// How long the formulas of one edit may take together.
const TIME: Duration = Duration::from_secs(10);
/// And how much longer for every block, so that a large region alone is no reason to fail.
const PER_BLOCK: Duration = Duration::from_nanos(200);
/// How often a loop may go round for one block.
const ROUNDS: u32 = 100_000;

/// Watches how long all formulas of an edit take. Once they are late they give nothing any more, so that the edit
/// comes to an end soon.
#[derive(Debug, Default)]
pub struct Clock {
    began: OnceLock<Instant>,
    blocks: AtomicU64,
    late: AtomicBool,
}

impl Clock {
    pub fn is_late(&self) -> bool {
        self.late.load(Ordering::Relaxed)
    }

    /// Look at the time.
    fn look(&self) -> bool {
        let blocks = self.blocks.load(Ordering::Relaxed).min(u32::MAX.into()) as u32;
        if self.began.get_or_init(Instant::now).elapsed() > TIME + PER_BLOCK * blocks {
            self.late.store(true, Ordering::Relaxed);
        }
        self.is_late()
    }

    /// Look at the time now and then, before a formula is worked out.
    fn over(&self, blocks: u64) -> bool {
        thread_local! {
            static COUNT: Cell<u8> = const { Cell::new(0) };
        }
        let n = COUNT.get().wrapping_add(1);
        COUNT.set(n);
        if n % 64 == 0 {
            self.blocks.fetch_add(64 * blocks, Ordering::Relaxed);
        }
        if n % 64 == 0 || self.began.get().is_none() { self.look() } else { self.is_late() }
    }
}

/// What a formula can ask the world.
pub trait Ask {
    /// The block at these coordinates of the formula: its number, `mode` 0 for the world.
    fn block(&self, _p: [f64; 3]) -> f64 {
        0.0
    }
}

impl Ask for () {}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    Near,
    And,
    Or,
    Xor,
    Shl,
    Shr,
}

#[derive(Clone, Debug)]
enum Node {
    Num(f64),
    Var(usize),
    Neg(Box<Node>),
    Not(Box<Node>),
    Bits(Box<Node>),
    /// So many times.
    Factorial(Box<Node>, usize),
    Two(Op, Box<Node>, Box<Node>),
    /// `a + b - c` and so on from the left. A tree of them would get as deep as the formula is long.
    Chain(Box<Node>, Vec<(Op, Node)>),
    Pick(Box<Node>, Box<Node>, Box<Node>),
    Set(usize, Box<Node>),
    /// The new value counts, or the old one.
    Step(usize, f64, bool),
    One(fn(f64) -> f64, Box<Node>),
    Call(Func, Vec<Node>),
    Seq(Vec<Node>),
    While {
        check: Box<Node>,
        body: Box<Node>,
        step: Option<Box<Node>>,
        first: bool,
    },
    Return(Box<Node>),
    Break,
    Continue,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Func {
    Min,
    Max,
    Atan2,
    Pow,
    Random,
    RandInt,
    Perlin,
    Voronoi,
    Ridged,
    Query,
    Rotate(usize, usize),
    Swap(usize, usize),
}

enum Stop {
    Value(f64),
    Break,
    Continue,
    Late,
}

type Step = std::result::Result<f64, Stop>;

/// A formula that has been read. Its first variables are the ones [`Expression::parse`] was given.
#[derive(Clone, Debug)]
pub struct Expression {
    body: Node,
    slots: usize,
    seed: u64,
    clock: Arc<Clock>,
    /// Whether [`Expression::row`] can work it out.
    even: bool,
}

/// Sixteen numbers at a time. The processor does several of them at once, and the formula is only walked through once.
pub type Row = [f64; 16];

impl Node {
    /// Whether every step of it is the same for all numbers. `free` is whether it may change variables there.
    fn even(&self, free: bool) -> bool {
        match self {
            Node::Num(_) | Node::Var(_) => true,
            Node::Neg(a) | Node::Not(a) | Node::One(_, a) => a.even(free),
            Node::Two(op, a, b) => a.even(free) && b.even_after(*op, free),
            Node::Chain(a, l) => a.even(free) && l.iter().all(|(op, b)| b.even_after(*op, free)),
            Node::Pick(c, a, b) => c.even(free) && a.even(false) && b.even(false),
            Node::Set(_, a) => free && a.even(free),
            Node::Step(..) => free,
            Node::Seq(l) => l.iter().all(|n| n.even(free)),
            Node::Call(Func::Min | Func::Max | Func::Atan2 | Func::Pow, l) => {
                l.len() <= 8 && l.iter().all(|n| n.even(free))
            }
            _ => false,
        }
    }

    fn even_after(&self, op: Op, free: bool) -> bool {
        match op {
            // What comes second is left out at times.
            Op::And | Op::Or => self.even(false),
            Op::Shl | Op::Shr => false,
            _ => self.even(free),
        }
    }

    fn row(&self, vars: &mut [Row]) -> Row {
        let two = |a: Row, b: Row, f: fn(f64, f64) -> f64| -> Row { std::array::from_fn(|i| f(a[i], b[i])) };
        match self {
            Node::Num(v) => [*v; 16],
            Node::Var(i) => vars[*i],
            Node::Neg(a) => a.row(vars).map(|v| -v),
            Node::Not(a) => a.row(vars).map(|v| truth(v <= 0.0)),
            Node::One(f, a) => a.row(vars).map(f),
            Node::Two(op, a, b) => {
                let a = a.row(vars);
                if let (Op::Pow, Node::Num(2.0)) = (op, &**b) {
                    return a.map(|v| v * v);
                }
                op.row(&a, &b.row(vars))
            }
            Node::Chain(a, l) => l.iter().fold(a.row(vars), |a, (op, b)| op.row(&a, &b.row(vars))),
            Node::Pick(c, a, b) => {
                let (c, a, b) = (c.row(vars), a.row(vars), b.row(vars));
                std::array::from_fn(|i| if c[i] > 0.0 { a[i] } else { b[i] })
            }
            Node::Set(i, a) => {
                vars[*i] = a.row(vars);
                vars[*i]
            }
            Node::Step(i, by, new) => {
                let old = vars[*i];
                vars[*i] = old.map(|v| v + by);
                if *new { vars[*i] } else { old }
            }
            Node::Seq(l) => l.iter().fold([0.0; 16], |_, n| n.row(vars)),
            Node::Call(f, l) => {
                let mut all = l.iter().map(|n| n.row(vars));
                let first = all.next().unwrap_or([0.0; 16]);
                match f {
                    Func::Max => all.fold(first, |a, b| two(a, b, f64::max)),
                    Func::Atan2 => two(first, all.next().unwrap_or([0.0; 16]), f64::atan2),
                    Func::Pow => two(first, all.next().unwrap_or([0.0; 16]), f64::powf),
                    _ => all.fold(first, |a, b| two(a, b, f64::min)),
                }
            }
            // `even` leaves them out.
            _ => [0.0; 16],
        }
    }
}

impl Op {
    fn one(self, a: f64, b: f64) -> f64 {
        match self {
            Op::Add => a + b,
            Op::Sub => a - b,
            Op::Mul => a * b,
            Op::Div => a / b,
            Op::Rem => a % b,
            Op::Pow if b == 2.0 => a * a,
            Op::Pow => a.powf(b),
            Op::Lt => truth(a < b),
            Op::Gt => truth(a > b),
            Op::Le => truth(a <= b),
            Op::Ge => truth(a >= b),
            Op::Eq => truth(a == b),
            Op::Ne => truth(a != b),
            Op::Near => truth((a - b).abs() < 1e-7),
            // The first one has been looked at, see `decided`.
            Op::And | Op::Or => truth(b > 0.0),
            Op::Xor => truth((a > 0.0) != (b > 0.0)),
            Op::Shl => (a as i64).wrapping_shl(b as u32) as f64,
            Op::Shr => (a as i64).wrapping_shr(b as u32) as f64,
        }
    }

    /// What comes out whatever the second number is.
    fn decided(self, a: f64) -> Option<f64> {
        match self {
            Op::And if a <= 0.0 => Some(0.0),
            Op::Or if a > 0.0 => Some(1.0),
            _ => None,
        }
    }

    fn row(self, a: &Row, b: &Row) -> Row {
        let with = |f: &dyn Fn(f64, f64) -> f64| -> Row { std::array::from_fn(|i| f(a[i], b[i])) };
        match self {
            // Written out, so that they become vector instructions.
            Op::Add => std::array::from_fn(|i| a[i] + b[i]),
            Op::Sub => std::array::from_fn(|i| a[i] - b[i]),
            Op::Mul => std::array::from_fn(|i| a[i] * b[i]),
            Op::Div => std::array::from_fn(|i| a[i] / b[i]),
            Op::Lt => std::array::from_fn(|i| truth(a[i] < b[i])),
            Op::Gt => std::array::from_fn(|i| truth(a[i] > b[i])),
            Op::Le => std::array::from_fn(|i| truth(a[i] <= b[i])),
            Op::Ge => std::array::from_fn(|i| truth(a[i] >= b[i])),
            Op::Rem => with(&|a, b| a % b),
            Op::Pow => with(&|a, b| if b == 2.0 { a * a } else { a.powf(b) }),
            Op::Eq => with(&|a, b| truth(a == b)),
            Op::Ne => with(&|a, b| truth(a != b)),
            Op::Near => with(&|a, b| truth((a - b).abs() < 1e-7)),
            Op::And => with(&|a, b| truth(!(a <= 0.0) && b > 0.0)),
            Op::Or => with(&|a, b| truth(a > 0.0 || b > 0.0)),
            Op::Xor => with(&|a, b| truth((a > 0.0) != (b > 0.0))),
            Op::Shl | Op::Shr => *a,
        }
    }
}

fn factorial(v: f64) -> f64 {
    (2..=(v.clamp(0.0, 171.0) as u32)).fold(1.0, |a, v| a * f64::from(v))
}

struct Run<'a> {
    clock: &'a Clock,
    vars: &'a mut [f64],
    ask: &'a dyn Ask,
    rng: noise::Rng,
    left: u32,
}

fn truth(v: bool) -> f64 {
    f64::from(u8::from(v))
}

impl Run<'_> {
    fn eval(&mut self, n: &Node) -> Step {
        Ok(match n {
            Node::Num(v) => *v,
            Node::Var(i) => self.vars[*i],
            Node::Two(op, a, b) => {
                let a = self.eval(a)?;
                match op.decided(a) {
                    Some(v) => v,
                    None => op.one(a, self.eval(b)?),
                }
            }
            Node::Chain(a, l) => {
                let mut a = self.eval(a)?;
                for (op, b) in l {
                    a = match op.decided(a) {
                        Some(v) => v,
                        None => op.one(a, self.eval(b)?),
                    };
                }
                a
            }
            Node::Neg(a) => -self.eval(a)?,
            Node::Not(a) => truth(self.eval(a)? <= 0.0),
            Node::Bits(a) => !(self.eval(a)? as i64) as f64,
            Node::Factorial(a, times) => {
                let mut v = self.eval(a)?;
                for _ in 0..*times {
                    let next = factorial(v);
                    // It soon stays the same.
                    if next == v {
                        break;
                    }
                    v = next;
                }
                v
            }
            Node::One(f, a) => f(self.eval(a)?),
            Node::Pick(c, a, b) => {
                if self.eval(c)? > 0.0 {
                    self.eval(a)?
                } else {
                    self.eval(b)?
                }
            }
            Node::Set(i, a) => {
                self.vars[*i] = self.eval(a)?;
                self.vars[*i]
            }
            Node::Step(i, by, new) => {
                let old = self.vars[*i];
                self.vars[*i] = old + by;
                if *new { old + by } else { old }
            }
            Node::Seq(l) => {
                let mut last = 0.0;
                for n in l {
                    last = self.eval(n)?;
                }
                last
            }
            Node::While { check, body, step, first } => {
                let mut last = 0.0;
                let mut go = *first;
                loop {
                    self.left -= 1;
                    if self.left == 0 {
                        // One block without an end is enough to know.
                        self.clock.late.store(true, Ordering::Relaxed);
                        return Err(Stop::Late);
                    }
                    if self.left.is_multiple_of(256) && self.clock.look() {
                        return Err(Stop::Late);
                    }
                    if !go && self.eval(check)? <= 0.0 {
                        return Ok(last);
                    }
                    go = false;
                    match self.eval(body) {
                        Err(Stop::Break) => return Ok(last),
                        Err(Stop::Continue) => {}
                        v => last = v?,
                    }
                    if let Some(s) = step {
                        self.eval(s)?;
                    }
                }
            }
            Node::Return(a) => return Err(Stop::Value(self.eval(a)?)),
            Node::Break => return Err(Stop::Break),
            Node::Continue => return Err(Stop::Continue),
            Node::Call(f, l) => self.call(*f, l)?,
        })
    }

    fn call(&mut self, f: Func, l: &[Node]) -> Step {
        let mut a = [0.0; 8];
        for (a, n) in a.iter_mut().zip(l) {
            *a = self.eval(n)?;
        }
        let a = &a[..l.len().min(8)];
        Ok(match f {
            Func::Min => a.iter().copied().fold(f64::INFINITY, f64::min),
            Func::Max => a.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            Func::Atan2 => a[0].atan2(a[1]),
            Func::Pow => a[0].powf(a[1]),
            Func::Random => self.rng.unit(),
            Func::RandInt => (self.rng.unit() * a[0]).floor(),
            Func::Perlin => {
                noise::octaves(a[0] as i64 as u64, [a[1], a[2], a[3]], a[4], a[5] as u32, a[6], noise::perlin)
            }
            Func::Voronoi => noise::voronoi(a[0] as i64 as u64, [a[1] * a[4], a[2] * a[4], a[3] * a[4]]),
            Func::Ridged => noise::octaves(a[0] as i64 as u64, [a[1], a[2], a[3]], a[4], a[5] as u32, 0.5, |s, p| {
                1.0 - noise::perlin(s, p).abs() * 2.0
            }),
            Func::Query => truth(self.ask.block([a[0], a[1], a[2]]) == a[3]),
            Func::Rotate(x, y) => {
                let (s, c) = a[0].sin_cos();
                let (p, q) = (self.vars[x], self.vars[y]);
                self.vars[x] = p * c - q * s;
                self.vars[y] = p * s + q * c;
                0.0
            }
            Func::Swap(x, y) => {
                self.vars.swap(x, y);
                0.0
            }
        })
    }
}

impl Expression {
    /// `names` are the variables that have a value from the beginning.
    pub fn parse(text: &str, names: &[&str]) -> Result<Self, String> {
        let mut p = Parse { t: tokens(text)?, i: 0, names: names.iter().map(|n| n.to_string()).collect(), deep: 0 };
        let body = p.statements(false)?;
        if p.i < p.t.len() {
            return Err(format!("{:?} does not belong there", p.t[p.i]));
        }
        let even = body.even(true);
        Ok(Self { body, slots: p.names.len(), seed: 0, clock: Arc::default(), even })
    }

    pub fn seeded(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// Share the time with the other formulas of an edit.
    pub fn timed(mut self, clock: &Arc<Clock>) -> Self {
        self.clock = clock.clone();
        self
    }

    /// Like [`run`](Self::run) for sixteen of each variable. `None` if this formula needs it one by one.
    pub fn row<const N: usize>(&self, first: &mut [Row; N]) -> Option<Row> {
        if !self.even {
            return None;
        }
        if self.clock.over(16) {
            return Some([0.0; 16]);
        }
        thread_local! {
            static VARS: RefCell<Vec<Row>> = const { RefCell::new(Vec::new()) };
        }
        VARS.with_borrow_mut(|vars| {
            vars.clear();
            vars.extend_from_slice(first);
            vars.resize(self.slots.max(N), [0.0; 16]);
            let v = self.body.row(vars);
            first.copy_from_slice(&vars[..N]);
            Some(v)
        })
    }

    /// Give the first variables these values and get them back as the formula left them. `None` if it takes too long.
    pub fn run<const N: usize>(&self, first: &mut [f64; N], ask: &dyn Ask) -> Option<f64> {
        if self.clock.over(1) {
            return None;
        }
        thread_local! {
            static VARS: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
        }
        VARS.with(|vars| {
            // A formula can ask for a block whose pattern is a formula.
            let mut own = vars.take();
            own.clear();
            own.extend_from_slice(first);
            own.resize(self.slots.max(N), 0.0);
            let seed = first.iter().fold(self.seed, |a, v| noise::mix(a ^ v.to_bits()));
            let mut run = Run { vars: &mut own, ask, rng: noise::Rng::new(seed), left: ROUNDS, clock: &self.clock };
            let v = match run.eval(&self.body) {
                Ok(v) | Err(Stop::Value(v)) => Some(v),
                Err(Stop::Late) => None,
                Err(_) => Some(0.0),
            };
            first.copy_from_slice(&own[..N]);
            vars.replace(own);
            v
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Num(f64),
    Name(String),
    Sign(&'static str),
}

const SIGNS: [&str; 41] = [
    "<<", ">>", "==", "!=", "~=", "<=", ">=", "&&", "||", "^^", "++", "--", "+=", "-=", "*=", "/=", "%=", "^=", "+",
    "-", "*", "/", "%", "^", "<", ">", "=", "!", "~", "?", ":", "(", ")", "{", "}", ",", ";", "**", "&", "|", "#",
];

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    if text.len() > 16_384 {
        return Err("That formula is too long".into());
    }
    while let Some(c) = rest.chars().next() {
        let len = if c.is_ascii_digit() || (c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit())) {
            let mut len = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
            if let Some(e) = rest[len..].strip_prefix(['e', 'E']) {
                let e = e.strip_prefix(['-', '+']).unwrap_or(e);
                let digits = e.find(|c: char| !c.is_ascii_digit()).unwrap_or(e.len());
                if digits > 0 {
                    len = rest.len() - e.len() + digits;
                }
            }
            out.push(Token::Num(rest[..len].parse().map_err(|_| format!("{} is no number", &rest[..len]))?));
            len
        } else if c.is_ascii_alphabetic() || c == '_' {
            let len = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
            out.push(Token::Name(rest[..len].to_ascii_lowercase()));
            len
        } else {
            let sign = SIGNS
                .iter()
                .find(|s| rest.starts_with(**s))
                .ok_or_else(|| format!("{c} means nothing in a formula"))?;
            out.push(Token::Sign(sign));
            sign.len()
        };
        rest = rest[len..].trim_start();
    }
    Ok(out)
}

struct Parse {
    t: Vec<Token>,
    i: usize,
    names: Vec<String>,
    deep: u32,
}

impl Parse {
    fn sign(&mut self, s: &str) -> bool {
        let hit = matches!(self.t.get(self.i), Some(Token::Sign(t)) if *t == s);
        self.i += hit as usize;
        hit
    }

    fn word(&mut self, s: &str) -> bool {
        let hit = matches!(self.t.get(self.i), Some(Token::Name(t)) if t == s);
        self.i += hit as usize;
        hit
    }

    fn need(&mut self, s: &str) -> Result<(), String> {
        if self.sign(s) {
            return Ok(());
        }
        Err(match self.t.get(self.i) {
            Some(t) => format!("There should be {s} before {t:?}"),
            None => format!("There should be {s} at the end"),
        })
    }

    fn slot(&mut self, name: &str) -> usize {
        self.names.iter().position(|n| n == name).unwrap_or_else(|| {
            self.names.push(name.into());
            self.names.len() - 1
        })
    }

    fn statements(&mut self, block: bool) -> Result<Node, String> {
        let mut l = Vec::new();
        while self.i < self.t.len() && !(block && matches!(self.t[self.i], Token::Sign("}"))) {
            if !self.sign(";") {
                l.push(self.statement()?);
            }
        }
        Ok(if l.len() == 1 { l.remove(0) } else { Node::Seq(l) })
    }

    fn statement(&mut self) -> Result<Node, String> {
        self.deep += 1;
        if self.deep > 64 {
            return Err("That formula is nested too deep".into());
        }
        let out = self.statement_inner();
        self.deep -= 1;
        out
    }

    fn statement_inner(&mut self) -> Result<Node, String> {
        if self.sign("{") {
            let l = self.statements(true)?;
            self.need("}")?;
            return Ok(l);
        }
        if self.word("if") {
            self.need("(")?;
            let c = self.expr()?;
            self.need(")")?;
            let a = self.statement()?;
            self.sign(";");
            let b = if self.word("else") { self.statement()? } else { Node::Num(0.0) };
            return Ok(Node::Pick(c.into(), a.into(), b.into()));
        }
        if self.word("while") {
            self.need("(")?;
            let check = self.expr()?;
            self.need(")")?;
            let body = self.statement()?;
            return Ok(Node::While { check: check.into(), body: body.into(), step: None, first: false });
        }
        if self.word("do") {
            let body = self.statement()?;
            self.sign(";");
            if !self.word("while") {
                return Err("do needs a while".into());
            }
            self.need("(")?;
            let check = self.expr()?;
            self.need(")")?;
            return Ok(Node::While { check: check.into(), body: body.into(), step: None, first: true });
        }
        if self.word("for") {
            self.need("(")?;
            let begin = self.i;
            // `for (i = 0, 9)` counts, the other one is that of Java.
            if let (Some(Token::Name(n)), Some(Token::Sign("="))) =
                (self.t.get(self.i).cloned(), self.t.get(self.i + 1))
            {
                self.i += 2;
                let from = self.expr()?;
                if self.sign(",") {
                    let to = self.expr()?;
                    self.need(")")?;
                    let i = self.slot(&n);
                    let end = self.slot(&format!(" end {}", self.i));
                    let body = self.statement()?;
                    let check = Node::Two(Op::Le, Node::Var(i).into(), Node::Var(end).into());
                    let run = Node::While {
                        check: check.into(),
                        body: body.into(),
                        step: Some(Node::Step(i, 1.0, true).into()),
                        first: false,
                    };
                    return Ok(Node::Seq(vec![Node::Set(i, from.into()), Node::Set(end, to.into()), run]));
                }
                self.i = begin;
            }
            let first = self.expr()?;
            self.need(";")?;
            let check = self.expr()?;
            self.need(";")?;
            let step = self.expr()?;
            self.need(")")?;
            let body = self.statement()?;
            return Ok(Node::Seq(vec![
                first,
                Node::While { check: check.into(), body: body.into(), step: Some(step.into()), first: false },
            ]));
        }
        if self.word("return") {
            return Ok(Node::Return(self.expr()?.into()));
        }
        if self.word("break") {
            return Ok(Node::Break);
        }
        if self.word("continue") {
            return Ok(Node::Continue);
        }
        self.expr()
    }

    fn expr(&mut self) -> Result<Node, String> {
        self.deep += 1;
        if self.deep > 64 {
            return Err("That formula is nested too deep".into());
        }
        let out = self.expr_inner();
        self.deep -= 1;
        out
    }

    fn expr_inner(&mut self) -> Result<Node, String> {
        if let (Some(Token::Name(n)), Some(Token::Sign(s))) =
            (self.t.get(self.i).cloned(), self.t.get(self.i + 1).cloned())
        {
            let op = match s {
                "=" => Some(None),
                "+=" => Some(Some(Op::Add)),
                "-=" => Some(Some(Op::Sub)),
                "*=" => Some(Some(Op::Mul)),
                "/=" => Some(Some(Op::Div)),
                "%=" => Some(Some(Op::Rem)),
                "^=" => Some(Some(Op::Pow)),
                _ => None,
            };
            if let Some(op) = op {
                self.i += 2;
                let v = self.expr()?;
                let i = self.slot(&n);
                return Ok(Node::Set(
                    i,
                    Box::new(match op {
                        None => v,
                        Some(op) => Node::Two(op, Node::Var(i).into(), v.into()),
                    }),
                ));
            }
        }
        let c = self.two(0)?;
        if self.sign("?") {
            let a = self.expr()?;
            self.need(":")?;
            let b = self.expr()?;
            return Ok(Node::Pick(c.into(), a.into(), b.into()));
        }
        Ok(c)
    }

    fn two(&mut self, level: usize) -> Result<Node, String> {
        const LEVELS: [&[(&str, Op)]; 8] = [
            &[("||", Op::Or)],
            &[("^^", Op::Xor)],
            &[("&&", Op::And)],
            &[("==", Op::Eq), ("!=", Op::Ne), ("~=", Op::Near)],
            &[("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt)],
            &[("<<", Op::Shl), (">>", Op::Shr)],
            &[("+", Op::Add), ("-", Op::Sub)],
            &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Rem)],
        ];
        let Some(ops) = LEVELS.get(level) else { return self.one() };
        let a = self.two(level + 1)?;
        let mut l = Vec::new();
        while let Some((_, op)) = ops.iter().find(|(s, _)| self.sign(s)) {
            l.push((*op, self.two(level + 1)?));
        }
        Ok(match l.len() {
            0 => a,
            1 => {
                let (op, b) = l.remove(0);
                Node::Two(op, a.into(), b.into())
            }
            _ => Node::Chain(a.into(), l),
        })
    }

    fn one(&mut self) -> Result<Node, String> {
        self.deep += 1;
        if self.deep > 64 {
            return Err("That formula is nested too deep".into());
        }
        let out = if self.sign("-") {
            Node::Neg(self.one()?.into())
        } else if self.sign("+") {
            self.one()?
        } else if self.sign("!") {
            Node::Not(self.one()?.into())
        } else if self.sign("~") {
            Node::Bits(self.one()?.into())
        } else {
            let mut a = self.atom()?;
            let mut times = 0;
            while self.sign("!") {
                times += 1;
            }
            if times > 0 {
                a = Node::Factorial(a.into(), times);
            }
            if self.sign("^") || self.sign("**") { Node::Two(Op::Pow, a.into(), self.one()?.into()) } else { a }
        };
        self.deep -= 1;
        Ok(out)
    }

    fn atom(&mut self) -> Result<Node, String> {
        for (s, by) in [("++", 1.0), ("--", -1.0)] {
            if self.sign(s) {
                let Some(Token::Name(n)) = self.t.get(self.i).cloned() else {
                    return Err(format!("{s} needs a variable"));
                };
                self.i += 1;
                return Ok(Node::Step(self.slot(&n), by, true));
            }
        }
        if self.sign("(") {
            let a = self.expr()?;
            self.need(")")?;
            return Ok(a);
        }
        let t = self.t.get(self.i).cloned().ok_or("The formula ends too early")?;
        self.i += 1;
        let n = match t {
            Token::Num(v) => return Ok(Node::Num(v)),
            Token::Name(n) => n,
            Token::Sign(s) => return Err(format!("{s} does not belong there")),
        };
        if self.sign("(") {
            let mut l = Vec::new();
            if !self.sign(")") {
                loop {
                    l.push(self.expr()?);
                    if self.sign(")") {
                        break;
                    }
                    self.need(",")?;
                }
            }
            return self.function(&n, l);
        }
        match n.as_str() {
            "pi" => return Ok(Node::Num(std::f64::consts::PI)),
            "e" => return Ok(Node::Num(std::f64::consts::E)),
            "true" => return Ok(Node::Num(1.0)),
            "false" => return Ok(Node::Num(0.0)),
            _ => {}
        }
        let next = self.t.get(self.i).cloned();
        let known = self.names.iter().position(|v| *v == n);
        let i = known.ok_or_else(|| format!("Nothing is called {n}"))?;
        for (s, by) in [("++", 1.0), ("--", -1.0)] {
            if next == Some(Token::Sign(s)) {
                self.i += 1;
                return Ok(Node::Step(i, by, false));
            }
        }
        Ok(Node::Var(i))
    }

    fn function(&mut self, name: &str, mut l: Vec<Node>) -> Result<Node, String> {
        let one: Option<fn(f64) -> f64> = Some(match name {
            "sin" => f64::sin,
            "cos" => f64::cos,
            "tan" => f64::tan,
            "asin" => f64::asin,
            "acos" => f64::acos,
            "atan" => f64::atan,
            "sinh" => f64::sinh,
            "cosh" => f64::cosh,
            "tanh" => f64::tanh,
            "sqrt" => f64::sqrt,
            "cbrt" => f64::cbrt,
            "abs" => f64::abs,
            "ceil" => f64::ceil,
            "floor" => f64::floor,
            "rint" => f64::round_ties_even,
            "round" => f64::round,
            "exp" => f64::exp,
            "ln" | "log" => f64::ln,
            "log10" => f64::log10,
            _ => |v| v,
        })
        .filter(|_| !matches!(name, "min" | "max") && KNOWN.iter().all(|k| k.0 != name));
        const KNOWN: [(&str, Func, usize); 12] = [
            ("min", Func::Min, 0),
            ("max", Func::Max, 0),
            ("atan2", Func::Atan2, 2),
            ("pow", Func::Pow, 2),
            ("random", Func::Random, 0),
            ("randint", Func::RandInt, 1),
            ("perlin", Func::Perlin, 7),
            ("voronoi", Func::Voronoi, 5),
            ("ridgedmulti", Func::Ridged, 6),
            ("query", Func::Query, 5),
            ("queryabs", Func::Query, 5),
            ("queryrel", Func::Query, 5),
        ];
        let known = [
            "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "sqrt", "cbrt", "abs", "ceil",
            "floor", "rint", "round", "exp", "ln", "log", "log10",
        ];
        if let Some(f) = one.filter(|_| known.contains(&name)) {
            if l.len() != 1 {
                return Err(format!("{name} takes one number"));
            }
            return Ok(Node::One(f, Box::new(l.remove(0))));
        }
        let var = |n: Option<&Node>| match n {
            Some(Node::Var(i)) => Ok(*i),
            _ => Err(format!("{name} needs variables")),
        };
        if name == "rotate" || name == "swap" {
            let (x, y) = (var(l.first())?, var(l.get(1))?);
            if l.len() != if name == "swap" { 2 } else { 3 } {
                return Err(format!("{name} takes other arguments"));
            }
            return Ok(if name == "swap" {
                Node::Call(Func::Swap(x, y), Vec::new())
            } else {
                Node::Call(Func::Rotate(x, y), l.split_off(2))
            });
        }
        let (_, f, n) = KNOWN.iter().find(|k| k.0 == name).ok_or_else(|| format!("There is no function {name}"))?;
        let ok = if matches!(f, Func::Min | Func::Max) { (1..=8).contains(&l.len()) } else { l.len() == *n };
        if !ok {
            return Err(format!("{name} takes {n} arguments"));
        }
        Ok(Node::Call(*f, l))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calc(s: &str) -> f64 {
        Expression::parse(s, &["x", "y"]).unwrap().run(&mut [3.0, 4.0], &()).unwrap()
    }

    #[test]
    fn rows_are_the_same_as_single_numbers() {
        for (text, even) in [
            ("(x*x+y*y+z*z) < 0.8", true),
            ("a = x+1; y -= 0.2*sin(a*5); y > z ? min(x, y, 2) : x^3 % 2", true),
            ("x > 0 && z != 1 || !(y >= 1)", true),
            ("i = x; atan2(x, y) + pow(x, 2) + i++ + -z + i", true),
            ("if (x > 0) y = 3; y", false),
            ("random() < 0.5", false),
            ("while (x < 3) x += 1", false),
        ] {
            let e = Expression::parse(text, &["x", "y", "z"]).unwrap();
            let at = |i: usize| [i as f64 * 0.3 - 2.0, 1.5, i as f64 - 4.0];
            let mut rows: [Row; 3] = std::array::from_fn(|k| std::array::from_fn(|i| at(i)[k]));
            let Some(row) = e.row(&mut rows) else {
                assert!(!even, "{text}");
                continue;
            };
            assert!(even, "{text}");
            for i in 0..16 {
                let mut one = at(i);
                assert_eq!(e.run(&mut one, &()), Some(row[i]), "{text}");
                assert_eq!(one, std::array::from_fn(|k| rows[k][i]), "{text}");
            }
        }
    }

    #[test]
    fn formulas() {
        for (s, v) in [
            ("1+2*3", 7.0),
            ("-2^2", -4.0),
            ("2^3^2", 512.0),
            ("(x*x+y*y)^0.5", 5.0),
            ("sqrt(x*x+y*y) == 5", 1.0),
            ("x < 2 || y >= 4 && 1", 1.0),
            ("a=2; a+=3; a*x", 15.0),
            ("s=0; for(i=1,4){s+=i}; s", 10.0),
            ("s=0; for(i=0;i<5;i++){ if(i==2) continue; if(i==4) break; s+=i }; s", 4.0),
            ("i=0; while(i<7) ++i; i", 7.0),
            ("if (x>5) 1; else return 9; 3", 9.0),
            ("x > 2 ? min(1,2,-3) : 8", -3.0),
            ("5! / 1e1", 12.0),
            ("rotate(x,y,pi/2); round(x)", -4.0),
            ("!(3~=3)", 0.0),
        ] {
            assert!((calc(s) - v).abs() < 1e-9, "{s} is {}", calc(s));
        }
        for bad in ["1+", "foo", "foo(1)", "(1", "1 2 $", "sin(1,2)", "}"] {
            assert!(Expression::parse(bad, &["x"]).is_err(), "{bad}");
        }
        assert!(Expression::parse("while(1){}", &[]).unwrap().run(&mut [0.0], &()).is_none());
        assert!(Expression::parse(&"(".repeat(9000), &[]).is_err());
    }

    #[test]
    fn long_formulas_are_not_deep() {
        // As much room as the threads that work edits out have, and a debug build takes more of it than a release.
        let small = std::thread::Builder::new().stack_size(2 << 20);
        let work = || {
            for (text, v) in [
                (format!("x{}", "+x".repeat(8000)), 24_003.0),
                (format!("x{}", "*1".repeat(8000)), 3.0),
                (format!("0{}", "||x".repeat(5000)), 1.0),
                (format!("x{}", "!".repeat(16_000)), f64::INFINITY),
                (format!("y-x{}", "-1+1".repeat(4000)), 1.0),
            ] {
                let e = Expression::parse(&text, &["x", "y"]).unwrap();
                assert_eq!(e.clone().run(&mut [3.0, 4.0], &()), Some(v), "{}", &text[..8]);
                if let Some(row) = e.row(&mut [[3.0; 16], [4.0; 16]]) {
                    assert_eq!(row, [v; 16], "{}", &text[..8]);
                }
            }
            for text in ["-", "!", "~", "(", "2^", "sin(", "x?", "if(1)", "while(0)", "{", "x=", "if(0)1;else "] {
                assert!(Expression::parse(&text.repeat(16_000 / text.len()), &["x"]).is_err(), "{text}");
            }
        };
        small.spawn(work).unwrap().join().unwrap();
    }

    #[test]
    fn late_formulas_stop_all_others_of_the_edit() {
        let clock = Arc::default();
        let of = |t: &str| Expression::parse(t, &["x"]).unwrap().timed(&clock);
        let (endless, fine) = (of("while(1){}"), of("x+1"));
        assert_eq!(fine.run(&mut [1.0], &()), Some(2.0));
        assert_eq!(endless.run(&mut [1.0], &()), None);
        assert!(clock.is_late());
        assert_eq!(fine.run(&mut [1.0], &()), None);
    }
}
