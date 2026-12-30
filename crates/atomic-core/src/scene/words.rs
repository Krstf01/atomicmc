//! What owners write into names of NPCs and lines of holograms: colors such as `&a`, places such as `{ONLINE}`, and
//! effects such as `<rainbow>`.

use crate::looks::{self, Facts};
use atomic_plugin_api::Text;
use atomic_protocol::text::java_mutf8;
use atomic_protocol::types::PacketWriter;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
use uuid::Uuid;

/// Something that is filled in when it is shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Var {
    Look(looks::Var),
    /// Players of a Service or an Instance, by its address.
    OnlineAt(String),
    WorldOnline,
    Time,
    Page,
    Pages,
    /// A value of the plugin that shows it, and whether it is different for some players.
    Own(String, bool),
}

const OWN: [(&str, Var); 4] =
    [("WORLD_ONLINE", Var::WorldOnline), ("TIME", Var::Time), ("PAGE", Var::Page), ("PAGES", Var::Pages)];

impl Var {
    fn named(name: &str) -> Option<Self> {
        if let Some(address) = name.strip_prefix("ONLINE:") {
            return Some(Var::OnlineAt(address.into()));
        }
        let own = OWN.iter().find(|v| v.0 == name).map(|v| v.1.clone());
        own.or_else(|| looks::VARS.iter().find(|v| v.0 == name && v.1 != looks::Var::Message).map(|v| Var::Look(v.1)))
    }

    /// Whether everybody sees something else here.
    fn is_personal(&self) -> bool {
        use looks::Var::*;
        matches!(self, Var::Look(Prefix | Name | Suffix | Rank | Ping) | Var::Own(_, true))
    }

    /// Whether it stays as it is for as long as nobody edits the page.
    fn is_fixed(&self) -> bool {
        use looks::Var::*;
        matches!(self, Var::Page | Var::Pages | Var::Own(..) | Var::Look(World | Instance | Service))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Style {
    color: Option<String>,
    bold: bool,
    italic: bool,
    underlined: bool,
    strikethrough: bool,
    obfuscated: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Words(String),
    Var(Var),
    /// One after the other, each for some ticks.
    Frames(u64, Vec<Words>),
}

#[derive(Clone, Debug, PartialEq)]
struct Span {
    style: Style,
    effect: Option<usize>,
    piece: Piece,
}

#[derive(Clone, Debug, PartialEq)]
enum Effect {
    Gradient(Vec<u32>),
    Rainbow,
    Flow,
    Wave(u32, u32),
    Burn(u32, u32),
    Colors,
    Typewriter,
    Scroll(usize),
}

impl Effect {
    fn moves(&self) -> bool {
        !matches!(self, Effect::Gradient(_) | Effect::Rainbow)
    }
}

/// One line, read once and shown often.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    spans: Vec<Span>,
    effects: Vec<Effect>,
}

/// How often something has to be looked at again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nature {
    /// Everybody sees something else.
    pub personal: bool,
    /// It has places whose value changes.
    pub changing: bool,
    /// It moves.
    pub moving: bool,
    /// It has values of a plugin, which says when they change.
    pub told: bool,
}

impl Nature {
    pub fn and(self, o: Self) -> Self {
        Self {
            personal: self.personal || o.personal,
            changing: self.changing || o.changing,
            moving: self.moving || o.moving,
            told: self.told || o.told,
        }
    }

    /// Whether it never has to be looked at again by itself.
    pub fn is_quiet(self) -> bool {
        !self.changing && !self.moving
    }

    pub fn is_still(self) -> bool {
        self.is_quiet() && !self.told
    }
}

/// `#rrggbb`
pub fn hex(s: &str) -> Option<u32> {
    let s = s.strip_prefix('#')?;
    if s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()) { u32::from_str_radix(s, 16).ok() } else { None }
}

/// A color by its code, name or as `#rrggbb`.
fn color(s: &str) -> Option<u32> {
    use crate::vanilla::server_state::{FORMAT_COLORS, FORMATS};
    let by_code =
        s.strip_prefix('&').filter(|c| c.len() == 1).and_then(|c| u32::from_str_radix(c, 16).ok()).map(|i| i as usize);
    let named = FORMATS[..16].iter().position(|n| n.eq_ignore_ascii_case(s));
    hex(s).or_else(|| by_code.or(named).map(|i| FORMAT_COLORS[i]))
}

const TAGS: &str = "<gradient:#rrggbb:#rrggbb>, <rainbow>, <flow>, <wave:#rrggbb:#rrggbb>, <burn:#rrggbb:#rrggbb>, <colors>, <typewriter>, <scroll:width> and <frames:ticks>";

/// `Ok(None)` when this is no effect at all, such as `<3`.
fn effect(name: &str, args: &[&str]) -> Result<Option<Effect>, String> {
    let two = |default: (u32, u32)| match args {
        [] => Ok(default),
        [a, b] => {
            color(a).zip(color(b)).ok_or_else(|| format!("<{name}> needs two colors, such as <{name}:#ff0000:#00ff00>"))
        }
        _ => Err(format!("<{name}> needs two colors, such as <{name}:#ff0000:#00ff00>")),
    };
    Ok(Some(match name {
        "gradient" => {
            let colors: Option<Vec<u32>> = args.iter().map(|a| color(a)).collect();
            Effect::Gradient(
                colors
                    .filter(|c| c.len() > 1)
                    .ok_or("<gradient> needs two or more colors, such as <gradient:#ff0000:#0000ff>")?,
            )
        }
        "rainbow" => Effect::Rainbow,
        "flow" => Effect::Flow,
        "colors" => Effect::Colors,
        "typewriter" => Effect::Typewriter,
        "wave" => two((0xFF_FFFF, 0xFFAA00)).map(|(a, b)| Effect::Wave(a, b))?,
        "burn" => two((0xFF_FFFF, 0xFFAA00)).map(|(a, b)| Effect::Burn(a, b))?,
        "scroll" => {
            let width = args.first().map_or(Ok(20), |a| a.parse()).ok().filter(|w| (1..=200).contains(w));
            Effect::Scroll(width.ok_or("<scroll:20> shows 20 letters at a time. The number is from 1 to 200")?)
        }
        _ => return Ok(None),
    }))
}

/// `<name:argument>` at the start of a text, with its length.
fn tag_at(s: &str) -> Option<(&str, usize)> {
    let end = s.strip_prefix('<')?.find('>')?;
    let inner = &s[1..=end];
    let fits = !inner.is_empty()
        && inner.len() <= 100
        && inner.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'#' | b':' | b'&' | b'_'));
    fits.then_some((inner, end + 2))
}

impl Words {
    pub fn parse(source: &str) -> Result<Self, String> {
        let mut out = Self::default();
        let mut style = Style::default();
        // Effects that are open: their number and how they are closed.
        let mut open: Vec<(usize, String)> = Vec::new();
        let mut word = String::new();
        let mut rest = source;
        while let Some(c) = rest.chars().next() {
            let effect_now = open.last().map(|o| o.0);
            let done = |word: &mut String, spans: &mut Vec<Span>, style: &Style| {
                if !word.is_empty() {
                    spans.push(Span {
                        style: style.clone(),
                        effect: effect_now,
                        piece: Piece::Words(std::mem::take(word)),
                    });
                }
            };
            if c == '&' {
                if let Some(code) = rest.get(1..8).filter(|h| hex(h).is_some()) {
                    done(&mut word, &mut out.spans, &style);
                    style = Style { color: Some(code.to_ascii_lowercase()), ..Style::default() };
                    rest = &rest[8..];
                    continue;
                }
                let next = rest[1..].chars().next().map(|c| c.to_ascii_lowercase());
                let new = match next {
                    Some(c) if c.is_ascii_hexdigit() => {
                        let i = c.to_digit(16).unwrap_or(0) as usize;
                        Some(Style { color: Some(crate::vanilla::server_state::FORMATS[i].into()), ..Style::default() })
                    }
                    Some('l') => Some(Style { bold: true, ..style.clone() }),
                    Some('o') => Some(Style { italic: true, ..style.clone() }),
                    Some('n') => Some(Style { underlined: true, ..style.clone() }),
                    Some('m') => Some(Style { strikethrough: true, ..style.clone() }),
                    Some('k') => Some(Style { obfuscated: true, ..style.clone() }),
                    Some('r') => Some(Style::default()),
                    _ => None,
                };
                if let Some(new) = new {
                    done(&mut word, &mut out.spans, &style);
                    style = new;
                    rest = &rest[2..];
                    continue;
                }
            }
            if c == '\\' {
                // What comes behind it is only a letter.
                if let Some(next) = rest[1..].chars().next().filter(|c| matches!(c, '\\' | '&' | '{' | '<' | '#')) {
                    word.push(next);
                    rest = &rest[2..];
                    continue;
                }
            }
            if c == '{' {
                let inner = rest[1..].find('}').map(|end| &rest[1..=end]);
                let name = inner.map(|i| i.split(':').next().unwrap_or(i));
                if let (Some(inner), true) = (
                    inner,
                    name.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')),
                ) {
                    let Some(var) = Var::named(inner) else {
                        let looks = looks::VARS.iter().filter(|v| v.1 != looks::Var::Message).map(|v| v.0);
                        let all: Vec<String> =
                            looks.chain(OWN.iter().map(|v| v.0)).map(|n| format!("{{{n}}}")).collect();
                        return Err(format!(
                            "There is no {{{inner}}}. There are {} and {{ONLINE:service}}",
                            all.join(" ")
                        ));
                    };
                    done(&mut word, &mut out.spans, &style);
                    out.spans.push(Span { style: style.clone(), effect: effect_now, piece: Piece::Var(var) });
                    rest = &rest[inner.len() + 2..];
                    continue;
                }
            }
            if let Some((tag, len)) = tag_at(rest) {
                if let Some(closed) = tag.strip_prefix('/') {
                    let same = |name: &str| name == closed || name == "#" && hex(closed).is_some();
                    if let Some(at) = open.iter().rposition(|o| same(&o.1)) {
                        done(&mut word, &mut out.spans, &style);
                        // `<#rrggbb>text</#rrggbb>` says its second color at the end.
                        if let (Some(end), Effect::Gradient(colors)) = (hex(closed), &mut out.effects[open[at].0]) {
                            colors.push(end);
                        }
                        open.truncate(at);
                        rest = &rest[len..];
                        continue;
                    }
                }
                let mut parts = tag.split(':');
                let name = parts.next().unwrap_or("");
                let args: Vec<&str> = parts.collect();
                if name == "frames" {
                    let ticks = args.first().map_or(Ok(20), |a| a.parse()).ok().filter(|t| (1..=72_000).contains(t));
                    let ticks = ticks
                        .ok_or("<frames:20>one|two</frames> shows each for 20 ticks. The number is from 1 to 72000")?;
                    let body = &rest[len..];
                    let end = body.find("</frames>").ok_or("<frames> needs </frames> at its end")?;
                    let frames: Vec<Words> = body[..end].split('|').map(Words::parse).collect::<Result<_, _>>()?;
                    done(&mut word, &mut out.spans, &style);
                    out.spans.push(Span { style: style.clone(), effect: None, piece: Piece::Frames(ticks, frames) });
                    rest = &body[end + "</frames>".len()..];
                    continue;
                }
                let new = match hex(tag) {
                    Some(begin) => Some(Effect::Gradient(vec![begin])),
                    None => effect(name, &args)?,
                };
                if let Some(new) = new {
                    done(&mut word, &mut out.spans, &style);
                    out.effects.push(new);
                    open.push((out.effects.len() - 1, if hex(tag).is_some() { "#".into() } else { name.into() }));
                    rest = &rest[len..];
                    continue;
                }
                if !args.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase()) {
                    return Err(format!("There is no effect <{name}>. There are {TAGS}"));
                }
            }
            word.push(c);
            rest = &rest[c.len_utf8()..];
        }
        if !word.is_empty() {
            out.spans.push(Span { style, effect: open.last().map(|o| o.0), piece: Piece::Words(word) });
        }
        Ok(out)
    }

    /// Put the values of a plugin into places such as `{coins}`.
    pub fn take_values(&mut self, values: &Values) {
        if values.is_empty() {
            return;
        }
        for span in std::mem::take(&mut self.spans) {
            let words = match span.piece {
                Piece::Words(words) => words,
                Piece::Frames(ticks, mut all) => {
                    all.iter_mut().for_each(|w| w.take_values(values));
                    self.spans.push(Span { piece: Piece::Frames(ticks, all), ..span });
                    continue;
                }
                piece => {
                    self.spans.push(Span { piece, ..span });
                    continue;
                }
            };
            let mut put =
                |piece: Piece| self.spans.push(Span { style: span.style.clone(), effect: span.effect, piece });
            let (mut done, mut from) = (0, 0);
            while let Some(begin) = words[from..].find('{').map(|i| from + i) {
                let name = words[begin + 1..].find('}').map(|end| &words[begin + 1..begin + 1 + end]);
                let Some(name) = name.filter(|n| values.has(n)) else {
                    from = begin + 1;
                    continue;
                };
                if done < begin {
                    put(Piece::Words(words[done..begin].into()));
                }
                put(Piece::Var(Var::Own(name.into(), values.is_personal(name))));
                done = begin + name.len() + 2;
                from = done;
            }
            if done < words.len() {
                put(Piece::Words(words[done..].into()));
            }
        }
    }

    pub fn nature(&self) -> Nature {
        let of_piece = |p: &Piece| match p {
            Piece::Words(_) => Nature::default(),
            Piece::Var(v) => Nature {
                personal: v.is_personal(),
                changing: !v.is_fixed(),
                moving: false,
                told: matches!(v, Var::Own(..)),
            },
            Piece::Frames(_, l) => {
                l.iter().map(Words::nature).fold(Nature { moving: true, ..Nature::default() }, Nature::and)
            }
        };
        let moving = self.spans.iter().any(|s| s.effect.is_some_and(|e| self.effects[e].moves()));
        self.spans.iter().map(|s| of_piece(&s.piece)).fold(Nature { moving, ..Nature::default() }, Nature::and)
    }

    /// The words with everything filled in, at some moment.
    pub(crate) fn fill(&self, see: &See) -> Vec<Text> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.spans.len() {
            let span = &self.spans[i];
            let Some(e) = span.effect else {
                match &span.piece {
                    Piece::Words(w) => out.push(span.style.on(Text::new(w))),
                    Piece::Var(v) => out.push(span.style.on(see.value(v))),
                    Piece::Frames(ticks, l) => out.extend(
                        l[(see.tick / ticks) as usize % l.len()].fill(see).into_iter().map(|t| span.style.on(t)),
                    ),
                }
                i += 1;
                continue;
            };
            let mut letters: Vec<(char, &Style)> = Vec::new();
            while let Some(s) = self.spans.get(i).filter(|s| s.effect == Some(e)) {
                match &s.piece {
                    Piece::Words(w) => letters.extend(w.chars().map(|c| (c, &s.style))),
                    Piece::Var(v) => {
                        letters.extend(see.value(v).plain().chars().map(|c| (c, &s.style)).collect::<Vec<_>>())
                    }
                    // They have effects of their own.
                    Piece::Frames(..) => {}
                }
                i += 1;
            }
            self.effects[e].apply(&letters, see.tick, &mut out);
        }
        out
    }

    /// How it reads without any style, with something as long as usual in place of what is filled in.
    pub fn plain(&self) -> String {
        let one = |p: &Piece| match p {
            Piece::Words(w) => w.clone(),
            Piece::Var(_) => "______".into(),
            Piece::Frames(_, l) => l.iter().map(Words::plain).max_by_key(|s| s.chars().count()).unwrap_or_default(),
        };
        self.spans.iter().map(|s| one(&s.piece)).collect()
    }
}

/// What a plugin has put in place of its own names, for everybody and for some.
#[derive(Clone, Debug, Default)]
pub struct Values {
    all: BTreeMap<String, Text>,
    each: FxHashMap<Uuid, BTreeMap<String, Text>>,
    /// Every name there ever was, and whether somebody had a value of their own. That decides which texts are apart, so
    /// it stays when they leave: the others go on seeing the same entities.
    names: BTreeMap<String, bool>,
}

impl Values {
    pub fn of(all: BTreeMap<String, Text>) -> Self {
        let names = all.keys().map(|n| (n.clone(), false)).collect();
        Self { all, names, ..Self::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.names.keys()
    }

    pub fn has(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    pub fn is_personal(&self, name: &str) -> bool {
        self.names.get(name).copied().unwrap_or(false)
    }

    /// How many names there would be with these.
    pub fn count_with<'a>(&self, more: impl Iterator<Item = &'a String>) -> usize {
        self.names.len() + more.filter(|n| !self.has(n)).count()
    }

    /// Set some, for everybody or for one. Says whether texts have to be made anew for them.
    pub fn set(&mut self, who: Option<Uuid>, values: BTreeMap<String, Text>) -> bool {
        let mut anew = false;
        for name in values.keys() {
            match self.names.get_mut(name) {
                Some(personal) => anew |= who.is_some() && !std::mem::replace(personal, true),
                None => {
                    self.names.insert(name.clone(), who.is_some());
                    anew = true;
                }
            }
        }
        match who {
            Some(who) => self.each.entry(who).or_default().extend(values),
            None => self.all.extend(values),
        }
        anew
    }

    /// Values for those names that have none yet.
    pub fn add(&mut self, mut more: Values) {
        more.all.retain(|n, _| !self.all.contains_key(n));
        self.set(None, more.all);
    }

    pub fn forget(&mut self, who: &Uuid) {
        self.each.remove(who);
    }

    fn get(&self, who: &Uuid, name: &str) -> Option<&Text> {
        self.each.get(who).and_then(|v| v.get(name)).or_else(|| self.all.get(name))
    }
}

/// Where what is filled in comes from.
pub(crate) struct See<'a> {
    pub values: &'a Values,
    pub facts: &'a Facts<'a>,
    pub tick: u64,
    pub page: usize,
    pub pages: usize,
}

impl See<'_> {
    fn value(&self, v: &Var) -> Text {
        let f = self.facts;
        let number = |n: usize| Text::new(n.to_string());
        match v {
            Var::Look(v) => f.text(*v).unwrap_or_else(|| Text::new("")),
            Var::Own(name, _) => self.values.get(&f.p.uuid, name).cloned().unwrap_or_else(|| Text::new("")),
            Var::Page => number(self.page + 1),
            Var::Pages => number(self.pages),
            Var::WorldOnline => {
                number(f.g.players.values().filter(|p| p.dimension.world == f.p.dimension.world).count())
            }
            Var::OnlineAt(address) => number(f.online_at(address)),
            Var::Time => {
                // A day begins at six in the morning.
                let t = (f.g.day_time(f.p.dimension) + 6000).rem_euclid(24_000);
                Text::new(format!("{:02}:{:02}", t / 1000, t % 1000 * 60 / 1000))
            }
        }
    }
}

impl Style {
    fn on(&self, mut t: Text) -> Text {
        if t.color.is_none() {
            t.color.clone_from(&self.color);
        }
        let flags = [
            (self.bold, &mut t.bold),
            (self.italic, &mut t.italic),
            (self.underlined, &mut t.underlined),
            (self.strikethrough, &mut t.strikethrough),
            (self.obfuscated, &mut t.obfuscated),
        ];
        flags.into_iter().filter(|f| f.0).for_each(|(_, to)| *to = to.or(Some(true)));
        t
    }
}

fn mix(a: u32, b: u32, t: f64) -> u32 {
    let part = |s: u32| {
        let (a, b) = (f64::from(a >> s & 255), f64::from(b >> s & 255));
        ((a + (b - a) * t.clamp(0.0, 1.0)).round() as u32) << s
    };
    part(16) | part(8) | part(0)
}

/// A color of the rainbow; 0 and 1 are both red.
fn hue(h: f64) -> u32 {
    let h = h.rem_euclid(1.0) * 6.0;
    let part = |shift: f64| {
        let d = ((h + shift).rem_euclid(6.0) - 3.0).abs() - 1.0;
        (d.clamp(0.0, 1.0) * 255.0).round() as u32
    };
    part(0.0) << 16 | part(4.0) << 8 | part(2.0)
}

impl Effect {
    fn apply(&self, letters: &[(char, &Style)], tick: u64, out: &mut Vec<Text>) {
        let n = letters.len();
        if n == 0 {
            return;
        }
        let t = tick as f64;
        let mut shown: Vec<(char, &Style)> = letters.to_vec();
        match self {
            Effect::Typewriter => {
                // A while with everything there, then from the start.
                shown.truncate((tick / 2) as usize % (n + 20) + 1);
            }
            Effect::Scroll(width) if n > *width => {
                let gap = [(' ', letters[0].1); 4];
                let all: Vec<_> = letters.iter().chain(&gap).copied().collect();
                let from = (tick / 4) as usize % all.len();
                shown = all.iter().cycle().skip(from).take(*width).copied().collect();
            }
            _ => {}
        }
        let color = |i: usize| -> Option<u32> {
            let at = i as f64 / (n.max(2) - 1) as f64;
            Some(match self {
                Effect::Gradient(colors) => {
                    let k = at * (colors.len() - 1) as f64;
                    let from = (k.floor() as usize).min(colors.len().saturating_sub(2));
                    mix(colors[from], *colors.get(from + 1).unwrap_or(&colors[from]), k - from as f64)
                }
                Effect::Rainbow => hue(i as f64 / n as f64),
                Effect::Flow => hue(i as f64 / n.max(12) as f64 - t / 60.0),
                Effect::Colors => hue(t / 100.0),
                Effect::Wave(a, b) => {
                    mix(*a, *b, ((i as f64 / 6.0 - t / 20.0) * std::f64::consts::TAU).sin() * 0.5 + 0.5)
                }
                Effect::Burn(a, b) => {
                    if i < (tick / 2) as usize % (n + 10) {
                        *b
                    } else {
                        *a
                    }
                }
                Effect::Typewriter | Effect::Scroll(_) => return None,
            })
        };
        // Letters next to each other that look the same go together.
        let mut last: Option<(Option<u32>, &Style)> = None;
        for (i, (c, style)) in shown.into_iter().enumerate() {
            let color = if c == ' ' && !(style.underlined || style.strikethrough) {
                last.map_or_else(|| color(i), |l| l.0)
            } else {
                color(i)
            };
            if last.is_some_and(|(k, s)| k == color && s == style) {
                if let Some(text) = out.last_mut().and_then(|t: &mut Text| t.text.as_mut()) {
                    text.push(c);
                    continue;
                }
            }
            let mut t = Text::new(c);
            if let Some(color) = color {
                t.color = Some(format!("#{color:06x}"));
            }
            out.push(style.on(t));
            last = Some((color, style));
        }
    }
}

fn name(w: &mut PacketWriter, kind: u8, key: &str) {
    w.write_u8(kind);
    w.write_u16(key.len() as u16);
    w.write_bytes(key.as_bytes());
}

/// The payload of a string in NBT.
fn string(w: &mut PacketWriter, s: &str) {
    let mut out = java_mutf8(s);
    out.truncate(usize::from(u16::MAX));
    w.write_u16(out.len() as u16);
    w.write_bytes(&out);
}

fn write_body(w: &mut PacketWriter, t: &Text) {
    match &t.translate {
        Some(key) => {
            name(w, 8, "translate");
            string(w, key);
        }
        None => {
            name(w, 8, "text");
            string(w, t.text.as_deref().unwrap_or_default());
        }
    }
    if let Some(color) = &t.color {
        name(w, 8, "color");
        string(w, color);
    }
    let flags = [
        ("bold", t.bold),
        ("italic", t.italic),
        ("underlined", t.underlined),
        ("strikethrough", t.strikethrough),
        ("obfuscated", t.obfuscated),
    ];
    for (key, on) in flags {
        if let Some(on) = on {
            name(w, 1, key);
            w.write_bool(on);
        }
    }
    write_list(w, &t.extra);
    w.write_u8(0);
}

fn write_list(w: &mut PacketWriter, l: &[Text]) {
    if !l.is_empty() {
        name(w, 9, "extra");
        w.write_u8(10);
        w.write_i32(l.len() as i32);
        l.iter().for_each(|t| write_body(w, t));
    }
}

/// Write a text as clients read it. Texts of lines are only looked at, so clicks and hints are left out.
pub fn write(w: &mut PacketWriter, parts: &[Text]) {
    w.write_u8(10);
    match parts {
        [one] => write_body(w, one),
        _ => {
            name(w, 8, "text");
            string(w, "");
            write_list(w, parts);
            w.write_u8(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(s: &str) -> Vec<(Option<String>, String)> {
        let w = Words::parse(s).unwrap();
        let text = |p: &Piece| match p {
            Piece::Words(w) => w.clone(),
            other => format!("{other:?}"),
        };
        w.spans.iter().map(|s| (s.style.color.clone(), text(&s.piece))).collect()
    }

    fn colors(source: &str, tick: u64) -> Vec<(String, String)> {
        let w = Words::parse(source).unwrap();
        let mut out = Vec::new();
        let letters: Vec<(char, &Style)> = w
            .spans
            .iter()
            .flat_map(|s| match &s.piece {
                Piece::Words(t) => t.chars().map(|c| (c, &s.style)).collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect();
        w.effects[0].apply(&letters, tick, &mut out);
        out.into_iter().map(|t| (t.text.unwrap(), t.color.unwrap_or_default())).collect()
    }

    #[test]
    fn colors_and_places_are_read() {
        let gray = Some("gray".to_string());
        assert_eq!(
            shape("&7Hi &#FF8800you & me <3"),
            [(gray, "Hi ".into()), (Some("#ff8800".into()), "you & me <3".into())]
        );
        assert_eq!(shape("{not one} {}"), [(None, "{not one} {}".into())]);
        let w = Words::parse("&l{NAME} &ris {ONLINE:survival/main}").unwrap();
        assert!(w.spans[0].style.bold && !w.spans[2].style.bold);
        assert_eq!(w.spans[3].piece, Piece::Var(Var::OnlineAt("survival/main".into())));
        assert_eq!(w.nature(), Nature { personal: true, changing: true, ..Nature::default() });
        assert!(Words::parse("Page {PAGE} of {PAGES} in {WORLD}").unwrap().nature().is_still());
        assert_eq!(Words::parse("&a").unwrap().spans, []);
        // Cut in the middle of a letter
        assert_eq!(shape("&#ff88ä0ö"), [(None, "&#ff88ä0ö".into())]);
        assert_eq!(shape("&ä"), [(None, "&ä".into())]);
    }

    #[test]
    fn mistakes_are_named() {
        let fails = |s: &str, part: &str| {
            let e = Words::parse(s).unwrap_err();
            assert!(e.contains(part), "{e}");
        };
        fails("{NAEM}", "There is no {NAEM}. There are {PREFIX}");
        fails("{MESSAGE}", "no {MESSAGE}");
        fails("<gradient:#ff0000>x", "two or more colors");
        fails("<wave:red>x", "two colors");
        fails("<rainbwo:1>x", "no effect <rainbwo>");
        fails("<frames:20>a|b", "</frames>");
        fails("<frames:0>a|b</frames>", "from 1 to 72000");
        fails("<scroll:0>a", "from 1 to 200");
        fails("<frames:20>a|{NOPE}</frames>", "{NOPE}");
    }

    #[test]
    fn effects_color_letters() {
        assert_eq!(
            colors("<gradient:#000000:#ff0000>abc</gradient>", 0),
            [("a", "#000000"), ("b", "#800000"), ("c", "#ff0000")].map(|(a, b)| (a.into(), b.into()))
        );
        // The way DecentHolograms writes them
        assert_eq!(colors("<#000000>abc</#00ff00>", 0)[2].1, "#00ff00");
        assert_eq!(colors("<rainbow>abcdef", 0)[0].1, "#ff0000");
        assert_eq!(colors("<rainbow>abcdef", 0)[2].1, "#00ff00");
        assert_eq!(colors("<rainbow>abcdef", 0), colors("<rainbow>abcdef", 50));
        assert_ne!(colors("<flow>abcdef", 0), colors("<flow>abcdef", 10));
        assert_eq!(
            colors("<burn:red:blue>abcd", 4),
            [("ab", "#5555ff"), ("cd", "#ff5555")].map(|(a, b)| (a.into(), b.into()))
        );
        assert_eq!(colors("<typewriter>abcd", 2), [("ab".to_string(), String::new())]);
        assert_eq!(colors("<typewriter>abcd", 30)[0].0, "abcd");
        assert_eq!(colors("<scroll:3>abcd", 8)[0].0, "cd ");
        assert_eq!(colors("<scroll:9>abcd", 8)[0].0, "abcd");
        // What is only one letter long or has no letters
        assert_eq!(colors("<gradient:#112233:#ff0000>a", 0)[0].1, "#112233");
        assert_eq!(colors("<#112233>a", 0)[0].1, "#112233");
    }

    #[test]
    fn frames_have_places_and_colors_of_their_own() {
        let w = Words::parse("&a<frames:10>&cred|{NAME}</frames> x").unwrap();
        assert_eq!(w.nature(), Nature { personal: true, changing: true, moving: true, told: false });
        assert_eq!(w.spans.len(), 2);
        assert_eq!(w.plain(), "______ x");
    }

    #[test]
    fn texts_are_the_nbt_of_minecraft() {
        let mut w = PacketWriter::new();
        write(&mut w, &[Text::new("a").red().bold()]);
        let mut expected = PacketWriter::new();
        crate::plugins::values::text(&Text::new("a").red().bold()).write_nbt(&mut expected);
        let read = |b: Vec<u8>| {
            let mut r = atomic_protocol::types::PacketReader::new(&b[1..]);
            crate::vanilla::nbt::read_payload(10, &mut r).unwrap()
        };
        assert_eq!(read(w.into_bytes()), read(expected.into_bytes()));
        let mut w = PacketWriter::new();
        write(&mut w, &[Text::new("a"), Text::new("äb")]);
        assert_eq!(crate::vanilla::nbt::compact(&read(w.into_bytes())), r#"{extra:[{text:"a"},{text:"äb"}],text:""}"#);
        // Java has two halves for it.
        let mut w = PacketWriter::new();
        string(&mut w, "😀");
        assert_eq!(w.into_bytes(), [0, 6, 0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80]);
    }

    #[test]
    fn letters_can_be_told_to_be_letters() {
        let w = Words::parse(r"&6a\&b \{NAME} \<rainbow> c\\d \x").unwrap();
        assert_eq!((w.plain().as_str(), w.spans.len()), (r"a&b {NAME} <rainbow> c\d \x", 1));
    }

    #[test]
    fn plugins_have_places_of_their_own() {
        let one = |text: &str| BTreeMap::from([("coins".to_string(), Text::new(text))]);
        let mut values = Values::of(one("5"));
        let mut w = Words::parse("&6You have {coins} of {cions}{coins}").unwrap();
        w.take_values(&values);
        let vars = |w: &Words| w.spans.iter().filter(|s| matches!(s.piece, Piece::Var(Var::Own(..)))).count();
        assert_eq!((w.spans.len(), vars(&w)), (4, 2));
        assert!(w.plain().contains(" of {cions}"));
        let told = Nature { told: true, ..Nature::default() };
        assert!(w.nature() == told && told.is_quiet() && !told.is_still());
        assert!(!values.set(None, one("5")) && values.set(Some(Uuid::nil()), one("6")));
        assert!(!values.set(Some(Uuid::nil()), one("6")) && !values.set(None, one("5")));
        let mut w = Words::parse("<rainbow>{coins}</rainbow>").unwrap();
        w.take_values(&values);
        assert!(w.nature().personal);
        assert_eq!(values.get(&Uuid::nil(), "coins").unwrap().plain(), "6");
        assert_eq!(values.get(&Uuid::max(), "coins").unwrap().plain(), "5");
        values.forget(&Uuid::nil());
        assert_eq!(values.get(&Uuid::nil(), "coins").unwrap().plain(), "5");
        assert!(values.is_personal("coins"));
    }
}
