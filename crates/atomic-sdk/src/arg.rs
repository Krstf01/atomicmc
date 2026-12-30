//! Arguments of commands. Each says what it accepts and which type the handler gets. The server checks and
//! completes them, so a handler never sees an argument that does not fit.
//!
//! | Argument | The handler gets | Somebody types |
//! | --- | --- | --- |
//! | [`integer`] | `i64` | `12` |
//! | [`decimal`] | `f64` | `0.5` |
//! | [`boolean`] | `bool` | `true` |
//! | [`word`] | `String` | `home` or `"my home"` |
//! | [`text`] | `String` | everything up to the end |
//! | [`line`] | `String` | everything up to the end, completed by the plugin |
//! | [`choice`] | `String` | one of a list |
//! | [`choice_by`] | a type of the plugin | the name of one of its things |
//! | [`custom`] | a type of the plugin | whatever the plugin understands |
//! | [`player`] | [`Player`] | somebody in this Instance |
//! | [`network_player`] | [`Player`] | anybody who is on the Network right now |
//! | [`known_player`] | [`Player`] | anybody who ever joined |
//! | [`destination`] | `String` | `survival` or `survival/main` |
//! | [`item`], [`block`] | `String`, [`Block`] | `diamond`, `oak_log[axis=y]` |
//! | [`block_pos`] | [`BlockPos`] | `~ ~1 ~` |
//! | [`dimension`] | [`Dimension`] | `the_nether` |
//! | [`duration`] | [`Duration`](std::time::Duration) | `1d12h` |

use crate::rt::{Provider, handlers};
use crate::{Block, BlockPos, Dimension, Error, ErrorCode, Player, Result, fail};
use atomic_plugin_api::{ArgKind, ArgSpec, ArgValue, Suggestion};
use std::rc::Rc;
use std::time::Duration;

/// Something that can stand in a command.
pub trait Arg: 'static {
    /// What the handler gets.
    type Value: 'static;

    #[doc(hidden)]
    fn spec(&self) -> ArgSpec;

    #[doc(hidden)]
    fn read(&self, value: Option<ArgValue>, sender: &Player) -> Result<Self::Value>;

    /// Let it be left out. The handler gets an `Option`.
    fn optional(self) -> Optional<Self>
    where
        Self: Sized,
    {
        Optional(self)
    }
}

fn misfit<T>() -> Result<T> {
    Err(Error::new(ErrorCode::Invalid, "The server and the plugin disagree about an argument"))
}

/// See [`Arg::optional`].
pub struct Optional<A>(A);

impl<A: Arg> Arg for Optional<A> {
    type Value = Option<A::Value>;

    fn spec(&self) -> ArgSpec {
        ArgSpec { optional: true, ..self.0.spec() }
    }

    fn read(&self, value: Option<ArgValue>, sender: &Player) -> Result<Self::Value> {
        value.map(|v| self.0.read(Some(v), sender)).transpose()
    }
}

/// An argument the server knows by itself.
pub struct Plain<T> {
    name: String,
    kind: ArgKind,
    read: fn(ArgValue) -> Option<T>,
}

impl<T: 'static> Arg for Plain<T> {
    type Value = T;

    fn spec(&self) -> ArgSpec {
        ArgSpec { name: self.name.clone(), kind: self.kind.clone(), optional: false }
    }

    fn read(&self, value: Option<ArgValue>, _: &Player) -> Result<T> {
        value.and_then(self.read).map_or_else(misfit, Ok)
    }
}

macro_rules! plain {
    ($(#[$doc:meta])* $name:ident: $kind:expr => $type:ty, $pattern:pat => $value:expr) => {
        $(#[$doc])*
        pub fn $name(name: &str) -> Plain<$type> {
            Plain { name: name.into(), kind: $kind, read: |v| match v { $pattern => Some($value), _ => None } }
        }
    };
}

plain!(/** A whole number. Limit it with [`Plain::min`] and [`Plain::max`]. */
    integer: ArgKind::Integer { min: None, max: None } => i64, ArgValue::Integer(v) => v);
plain!(/** A number with a fraction. */
    decimal: ArgKind::Decimal { min: None, max: None } => f64, ArgValue::Decimal(v) => v);
plain!(/** `true` or `false`. */
    boolean: ArgKind::Boolean => bool, ArgValue::Boolean(v) => v);
plain!(/** One word, or several in quotes. */
    word: ArgKind::Word => String, ArgValue::Text(v) => v);
plain!(/** Everything up to the end of the line. Has to be the last argument. */
    text: ArgKind::Text => String, ArgValue::Text(v) => v);
plain!(/** Somebody who is in this Instance. */
    player: ArgKind::Player => Player, ArgValue::Player(v) => v);
plain!(/** Anybody who has been on the Network, whether online or not. */
    known_player: ArgKind::KnownPlayer => Player, ArgValue::Player(v) => v);
plain!(/** A Service or Instance the sender may go to, for [`transfer`](crate::PlayerExt::transfer). */
    destination: ArgKind::Destination => String, ArgValue::Text(v) => v);
plain!(/** The id of an item, such as `minecraft:diamond`. */
    item: ArgKind::Item => String, ArgValue::Text(v) => v);
plain!(/** A block, with properties if somebody types them. */
    block: ArgKind::Block => Block, ArgValue::Text(v) => Block(v));
plain!(/** Three coordinates. `~` counts from the sender. */
    block_pos: ArgKind::BlockPos => BlockPos, ArgValue::BlockPos(v) => v);
plain!(/** `overworld`, `the_nether` or `the_end`. */
    dimension: ArgKind::Dimension => Dimension, ArgValue::Dimension(v) => v);
plain!(/** A time such as `90s`, `15m`, `12h`, `7d` or `1d12h`. */
    duration: ArgKind::Duration => Duration, ArgValue::Seconds(v) => Duration::from_secs(v));

impl Plain<i64> {
    pub fn min(mut self, least: i64) -> Self {
        if let ArgKind::Integer { min, .. } = &mut self.kind {
            *min = Some(least);
        }
        self
    }

    pub fn max(mut self, most: i64) -> Self {
        if let ArgKind::Integer { max, .. } = &mut self.kind {
            *max = Some(most);
        }
        self
    }
}

impl Plain<f64> {
    pub fn min(mut self, least: f64) -> Self {
        if let ArgKind::Decimal { min, .. } = &mut self.kind {
            *min = Some(least);
        }
        self
    }

    pub fn max(mut self, most: f64) -> Self {
        if let ArgKind::Decimal { max, .. } = &mut self.kind {
            *max = Some(most);
        }
        self
    }
}

/// One of a fixed list of words: `arg::choice("mode", ["easy", "hard"])`.
pub fn choice<S: Into<String>>(name: &str, values: impl IntoIterator<Item = S>) -> Plain<String> {
    let values = values.into_iter().map(Into::into).collect();
    Plain {
        name: name.into(),
        kind: ArgKind::Choice { values },
        read: |v| match v {
            ArgValue::Text(v) => Some(v),
            _ => None,
        },
    }
}

/// See [`line`].
pub struct Line {
    name: String,
    provider: u32,
}

impl Arg for Line {
    type Value = String;

    fn spec(&self) -> ArgSpec {
        ArgSpec { name: self.name.clone(), kind: ArgKind::Line { provider: self.provider }, optional: false }
    }

    fn read(&self, value: Option<ArgValue>, _: &Player) -> Result<String> {
        match value {
            Some(ArgValue::Text(typed)) => Ok(typed),
            _ => misfit(),
        }
    }
}

/// Everything up to the end of the line, for a plugin that takes it apart itself. Has to be the last argument.
/// `suggest` gets the words before the one that is being typed, and completes that one. The server only shows
/// suggestions that go on from it. Since 1.3.
///
/// ```
/// # use atomic_sdk::prelude::*;
/// # fn setup(app: &mut App) -> Result<()> {
/// app.command("paint")
///     .arg(arg::line("colors", |_, before, _| {
///         let left = ["red", "green", "blue"].into_iter().filter(|c| !before.contains(c));
///         Ok(left.map(String::from).collect())
///     }))
///     .run(|cx, (colors,)| cx.reply(format!("{} colors", colors.split_whitespace().count())));
/// # Ok(())
/// # }
/// ```
pub fn line(name: &str, suggest: impl Fn(&Player, &[&str], &str) -> Result<Vec<String>> + 'static) -> Line {
    let provider: Provider = Rc::new(move |sender, typed, previous| {
        let before = match previous.last() {
            Some(Some(ArgValue::Text(t))) => t.split_whitespace().collect(),
            _ => Vec::new(),
        };
        Ok(suggest(sender, &before, typed)?.into_iter().map(Suggestion::from).collect())
    });
    Line { name: name.into(), provider: provide(provider) }
}

fn provide(provider: Provider) -> u32 {
    handlers(|h| {
        h.providers.push(provider);
        h.providers.len() as u32 - 1
    })
}

/// See [`choice_by`] and [`custom`].
pub struct Custom<T> {
    name: String,
    provider: u32,
    resolve: Rc<dyn Fn(&Player, &str) -> Result<T>>,
}

impl<T: 'static> Arg for Custom<T> {
    type Value = T;

    fn spec(&self) -> ArgSpec {
        ArgSpec { name: self.name.clone(), kind: ArgKind::Dynamic { provider: self.provider }, optional: false }
    }

    fn read(&self, value: Option<ArgValue>, sender: &Player) -> Result<T> {
        match value {
            Some(ArgValue::Text(typed)) => (self.resolve)(sender, &typed),
            _ => misfit(),
        }
    }
}

/// One of the things a plugin has at the moment, by name. `all` gives what the sender may pick from. It is asked
/// for suggestions and again when the command runs, so something that is gone by then is not found.
///
/// ```
/// # use atomic_sdk::prelude::*;
/// #[derive(Clone)]
/// struct Warp { name: String, at: Position }
///
/// fn setup(app: &mut App) -> Result<()> {
///     let warps = vec![Warp { name: "mine".into(), at: Position::new(Dimension::Overworld, 0.5, 64.0, 0.5) }];
///     app.command("warp")
///         .arg(arg::choice_by("warp", move |_sender| Ok(warps.clone()), |warp: &Warp| warp.name.clone()))
///         .run(|cx, (warp,)| cx.player.teleport(warp.at));
///     Ok(())
/// }
/// ```
pub fn choice_by<T: 'static>(
    name: &str,
    all: impl Fn(&Player) -> Result<Vec<T>> + 'static,
    key: impl Fn(&T) -> String + 'static,
) -> Custom<T> {
    let parts = Rc::new((all, key));
    let (what, find) = (name.to_string(), parts.clone());
    custom(
        name,
        move |sender, typed| match find.0(sender)?.into_iter().find(|t| find.1(t).eq_ignore_ascii_case(typed)) {
            Some(found) => Ok(found),
            None => fail(format!("There is no {what} named {typed}")),
        },
        move |sender, _| Ok(parts.0(sender)?.iter().map(&parts.1).collect()),
    )
}

/// Anybody who is on the Network right now, for [`teleport_to`](crate::PlayerExt::teleport_to). A plugin of a Service finds
/// those in its Service, and one of an Instance those who are here. Since 1.5.
pub fn network_player(name: &str) -> Custom<Player> {
    fn all() -> Vec<Player> {
        match crate::network::players() {
            Ok(all) => all.into_iter().map(|l| l.player).collect(),
            Err(_) => crate::server::players(),
        }
    }
    custom(
        name,
        |_, typed| match all().into_iter().find(|p| p.name.eq_ignore_ascii_case(typed)) {
            Some(found) => Ok(found),
            None => fail(format!("{typed} is not online")),
        },
        |_, _| Ok(all().into_iter().map(|p| p.name).collect()),
    )
}

/// An argument of the plugin's own: one word, which `resolve` turns into a value or an error, and `suggest`
/// completes. The server only shows suggestions that begin with what is typed already.
pub fn custom<T: 'static>(
    name: &str,
    resolve: impl Fn(&Player, &str) -> Result<T> + 'static,
    suggest: impl Fn(&Player, &str) -> Result<Vec<String>> + 'static,
) -> Custom<T> {
    let provider: Provider = Rc::new(move |sender, typed, _| {
        Ok(suggest(sender, typed)?.into_iter().map(Suggestion::from).collect())
    });
    Custom { name: name.into(), provider: provide(provider), resolve: Rc::new(resolve) }
}
