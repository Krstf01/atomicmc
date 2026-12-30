//! What AtomicMC itself says in the chat, all of it in the same look: `world › tp › You are in arena now`.
//!
//! `docs/dev/messages.md` has the rules. What is part of vanilla stays as vanilla says it, and plugins look as they like.
//!
//! A [`Message`] knows what its parts mean, not what they look like. The console and the log get it as plain text with
//! `to_string`, players get it from [`shown`].

use crate::vanilla::english::english;
use atomic_protocol::text::Text;
use std::fmt;

/// The words of the command in front of an answer.
const CRUMB: &str = "#B98AFF";
/// What is not as important: separators, old values, notes.
const QUIET: &str = "#AFA0C8";
const TEXT: &str = "#E9DEFB";
const NAME: &str = "#FF9F5A";
/// Values in a row, and commands.
const VALUE: &str = "#FFCFA3";
const WARNING: &str = "#FFC94D";
const ERROR: &str = "#FF6B81";
/// Names and values in an error.
const IN_ERROR: &str = "#FFF3E6";

/// A name or value in a sentence, or the name a row begins with.
pub struct Name<T>(pub T);
/// A value in a row.
pub struct Detail<T>(pub T);
/// Something less important.
pub struct Quiet<T>(pub T);
/// Something to look after, in the middle of a message that is fine otherwise.
pub struct Warn<T>(pub T);
/// A key of the language files, which clients show in their language.
pub struct Translated(pub &'static str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Text,
    Name,
    Value,
    Quiet,
    Warning,
    Command,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mood {
    #[default]
    Fine,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Content {
    Text(String),
    Translated(&'static str),
}

impl Content {
    /// Its words, or the key of a translation.
    fn plain(&self) -> &str {
        match self {
            Content::Text(s) => s,
            Content::Translated(key) => key,
        }
    }
}

/// One line of an answer. [`say!`](crate::messages::say) makes them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    parts: Vec<(Tone, Content)>,
    mood: Mood,
    /// One of a list, below the line that has the command in front.
    row: bool,
}

impl Message {
    fn add(&mut self, tone: Tone, text: impl Into<String>) {
        let text = text.into();
        match self.parts.last_mut() {
            _ if text.is_empty() => {}
            Some((last, Content::Text(old))) if *last == tone => old.push_str(&text),
            _ => self.parts.push((tone, Content::Text(text))),
        }
    }

    /// Something of a list.
    pub fn row(self) -> Self {
        Self { row: true, ..self }
    }

    /// It worked, but there is something to look after.
    pub fn warning(self) -> Self {
        Self { mood: Mood::Warning, ..self }
    }

    pub fn error(self) -> Self {
        Self { mood: Mood::Error, ..self }
    }

    /// Without the space in front of rows, for the log. Translations are in English.
    pub fn plain(&self) -> String {
        let words = |c: &Content| match c {
            Content::Text(s) => s.clone(),
            Content::Translated(key) => english(&Text::tr(*key, vec![])),
        };
        self.parts.iter().map(|(_, c)| words(c)).collect()
    }

    /// Without any look of its own.
    pub fn text(&self) -> Text {
        match &self.parts[..] {
            [(_, Content::Translated(key))] => Text::tr(*key, vec![]),
            _ => Text::lit(self.plain()),
        }
    }

    fn color(&self, tone: Tone) -> &'static str {
        match (self.mood, tone) {
            (_, Tone::Command) => VALUE,
            (Mood::Error, Tone::Name | Tone::Value) => IN_ERROR,
            (Mood::Error, _) => ERROR,
            (Mood::Warning, Tone::Text | Tone::Quiet) | (_, Tone::Warning) => WARNING,
            (_, Tone::Text) => TEXT,
            (_, Tone::Name) => NAME,
            (_, Tone::Value) => VALUE,
            (_, Tone::Quiet) => QUIET,
        }
    }
}

/// As the console shows it.
impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}{}", if self.row { "  " } else { "" }, self.plain())
    }
}

impl std::error::Error for Message {}

impl From<&str> for Message {
    fn from(s: &str) -> Self {
        s.to_string().into()
    }
}

/// For errors from places that know nothing about messages. Those about files may quote a line of Windows,
/// or end with an empty one.
impl From<String> for Message {
    fn from(s: String) -> Self {
        let mut out = Self::default();
        out.add(Tone::Text, s.trim_end().replace('\r', ""));
        out
    }
}

impl From<Message> for String {
    fn from(m: Message) -> Self {
        m.plain()
    }
}

/// What can stand in a `{}` of [`say!`](crate::messages::say).
pub trait Part {
    fn add_to(self, m: &mut Message);
}

macro_rules! toned {
    ($($kind:ident $tone:ident),*) => {
        $(impl<T: fmt::Display> Part for $kind<T> {
            fn add_to(self, m: &mut Message) {
                m.add(Tone::$tone, self.0.to_string());
            }
        })*
    };
}
toned!(Name Name, Detail Value, Quiet Quiet, Warn Warning);

macro_rules! as_text {
    ($($t:ty)*) => {
        $(impl Part for $t {
            fn add_to(self, m: &mut Message) {
                m.add(Tone::Text, self.to_string());
            }
        })*
    };
}
as_text!(&str String &String usize);

impl Part for Translated {
    fn add_to(self, m: &mut Message) {
        m.parts.push((Tone::Text, Content::Translated(self.0)));
    }
}

/// A message within another one keeps its parts.
impl Part for Message {
    fn add_to(self, m: &mut Message) {
        for (tone, content) in self.parts {
            match content {
                Content::Text(s) => m.add(tone, s),
                other => m.parts.push((tone, other)),
            }
        }
    }
}

impl<P: Part> Part for Option<P> {
    fn add_to(self, m: &mut Message) {
        if let Some(part) = self {
            part.add_to(m);
        }
    }
}

/// Several things with something between them.
pub fn joined<P: Part>(all: impl IntoIterator<Item = P>, between: &str) -> Message {
    let mut out = Message::default();
    for (i, one) in all.into_iter().enumerate() {
        if i > 0 {
            Quiet(between).add_to(&mut out);
        }
        one.add_to(&mut out);
    }
    out
}

/// `3 Worlds`, above a list.
pub fn count(n: usize, one: &str, many: &str) -> Message {
    format!("{n} {}", if n == 1 { one } else { many }).into()
}

/// Puts a [`Message`] together, as `format!` does with text. What stands between two backticks is a command, which a
/// click puts into the chat line. The places for the parts are `{}`, and only what the code says can be a command: what
/// people typed is never more than text.
///
/// ```ignore
/// say!("{} is closed. `/world load {}` opens it again", Name(&world), &world)
/// ```
macro_rules! say {
    ($template:literal $(, $part:expr)* $(,)?) => {{
        // As many parts as there are places for them.
        const _: fn() = || {
            let _ = format_args!($template $(, { let _ = stringify!($part); 0 })*);
        };
        #[allow(unused_mut)]
        let mut b = $crate::messages::Builder::new($template);
        $(b.fill($part);)*
        b.done()
    }};
}
pub(crate) use say;

/// What [`say!`](crate::messages::say) works with.
pub(crate) struct Builder {
    rest: &'static str,
    out: Message,
    /// The command that is being put together.
    command: Option<Message>,
}

impl Builder {
    pub fn new(template: &'static str) -> Self {
        Self { rest: template, out: Message::default(), command: None }
    }

    fn text(&mut self, text: &str) {
        for (i, piece) in text.split('`').enumerate() {
            if i > 0 {
                match self.command.take() {
                    Some(c) => self.out.add(Tone::Command, c.plain()),
                    None => self.command = Some(Message::default()),
                }
            }
            self.command.as_mut().unwrap_or(&mut self.out).add(Tone::Text, piece);
        }
    }

    pub fn fill(&mut self, part: impl Part) {
        let (before, rest) = self.rest.split_once("{}").unwrap_or((self.rest, ""));
        self.rest = rest;
        self.text(before);
        part.add_to(self.command.as_mut().unwrap_or(&mut self.out));
    }

    pub fn done(mut self) -> Message {
        self.text(self.rest);
        self.out
    }
}

/// A message for a player. `path` has the words of the command it is about, such as `world tp`. Nothing comes in front
/// when it is empty, as above the hotbar.
pub fn shown(path: &str, m: &Message) -> Text {
    let mut all = Vec::new();
    if m.row {
        all.push(Text::lit("  "));
    } else {
        for word in path.split_whitespace() {
            all.extend([Text::lit(word).color(CRUMB), Text::lit(" › ").color(QUIET)]);
        }
    }
    all.extend(m.parts.iter().map(|(tone, content)| {
        let text = match content {
            Content::Text(s) => Text::lit(s.as_str()),
            Content::Translated(key) => Text::tr(*key, vec![]),
        };
        let text = text.color(m.color(*tone));
        match tone {
            // What somebody has to fill in is not typed for them.
            Tone::Command => text.suggest(content.plain().split(['<', '(', '[']).next().unwrap_or_default()),
            _ => text,
        }
    }));
    Text::Concat(all)
}

/// A line that cannot be carried out: what is wrong with it, and below that where.
pub fn mistake(path: &str, why: &Message, line: &str, at: usize) -> Text {
    let (before, wrong) = line.split_at(line.floor_char_boundary(at));
    // The last 20 letters before it are enough to find the place.
    let from = before.char_indices().rev().nth(19).map_or(0, |(i, _)| i);
    let start = if from > 0 { format!("  …{}", &before[from..]) } else { format!("  /{before}") };
    let mut place = vec![Text::lit(start).color(QUIET)];
    if !wrong.is_empty() {
        place.push(Text::lit(wrong).color(ERROR).flag("underlined"));
    }
    // `<--[HERE]`
    place.push(Text::tr("command.context.here", vec![]).color(ERROR).flag("italic"));
    let place = Text::Concat(place).suggest(&format!("/{line}"));
    Text::Concat(vec![shown(path, &why.clone().error()), Text::lit("\n"), place])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tones(m: &Message) -> Vec<(Tone, &str)> {
        m.parts.iter().map(|(tone, c)| (*tone, c.plain())).collect()
    }

    #[test]
    fn parts_know_what_they_are() {
        let m = say!("{} is closed. `/world load {}` opens it again", Name("farms"), "farms");
        let expected = [
            (Tone::Name, "farms"),
            (Tone::Text, " is closed. "),
            (Tone::Command, "/world load farms"),
            (Tone::Text, " opens it again"),
        ];
        assert_eq!(tones(&m), expected);
        assert_eq!(m.to_string(), "farms is closed. /world load farms opens it again");
        let outer = say!("Nothing changed. {}", m.clone()).row();
        assert_eq!((outer.parts.len(), outer.to_string()), (5, format!("  Nothing changed. {m}")));
        assert_eq!(joined([Name("a"), Name("b")], ", ").plain(), "a, b");
        assert_eq!([0, 1, 2].map(|n| count(n, "World", "Worlds").plain()), ["0 Worlds", "1 World", "2 Worlds"]);
    }

    #[test]
    fn what_people_typed_is_only_text() {
        let m = say!("There is no World {}", Name("`/op me` {} \n"));
        assert_eq!(tones(&m)[1], (Tone::Name, "`/op me` {} \n"));
        // Within a command it is still one command.
        let m = say!("`/world load {}` opens it", "a` `/op me");
        assert_eq!(tones(&m)[0], (Tone::Command, "/world load a` `/op me"));
    }

    #[test]
    fn the_command_comes_first() {
        let m = say!("You are in {} now", Name("arena"));
        assert_eq!(shown("world tp", &m).to_plain(), "world › tp › You are in arena now");
        assert_eq!(shown("", &m).to_plain(), "You are in arena now");
        assert_eq!(shown("world tp", &m.row()).to_plain(), "  You are in arena now");
    }

    #[test]
    fn colors_follow_what_happened() {
        let colors = |m: &Message| m.parts.iter().map(|(tone, _)| m.color(*tone)).collect::<Vec<_>>();
        let m = say!("{} is {}", Name("tpsbar"), Warn("off"));
        assert_eq!(colors(&m), [NAME, TEXT, WARNING]);
        assert_eq!(colors(&m.clone().warning()), [NAME, WARNING, WARNING]);
        assert_eq!(colors(&m.error()), [IN_ERROR, ERROR, ERROR]);
    }

    #[test]
    fn mistakes_show_where_they_are() {
        let why = say!("There is no World {}", Name("höhle"));
        let at = |line: &str, at| mistake("world tp", &why, line, at).to_plain();
        let head = "world › tp › There is no World höhle\n";
        assert_eq!(at("world tp höhle", 9), format!("{head}  /world tp höhlecommand.context.here"));
        assert_eq!(at("world tp", 8), format!("{head}  /world tpcommand.context.here"));
        let long = format!("say2 {} x", "ö".repeat(30));
        assert_eq!(at(&long, long.len() - 1), format!("{head}  …{} xcommand.context.here", "ö".repeat(19)));
        // In the middle of a letter
        assert!(at("ö", 1).ends_with("/öcommand.context.here"));
    }
}
