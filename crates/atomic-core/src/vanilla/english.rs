//! Texts in English, for the console and the log. Players get the keys, and their client translates.

use super::nbt::{Compound, Tag, read_payload};
use atomic_protocol::text::Text;
use atomic_protocol::types::PacketReader;

/// `Component.getString` on a server. Only texts the console and the log need are known
/// (`ENGLISH` in `tools/gen_vanilla_pack.py`); of others the key is left.
pub fn english(t: &Text) -> String {
    match t {
        Text::Translate { key, args } => translated(key, None, &args.iter().map(english).collect::<Vec<_>>()),
        Text::Concat(parts) => parts.iter().map(english).collect(),
        Text::Styled(t, _) => english(t),
        // Somebody wrote it as a component, such as the name of a mob.
        Text::Raw { body, plain } if body.windows(9).any(|w| w == b"translate") => {
            let whole: Vec<u8> = body.iter().copied().chain([0]).collect();
            read_payload(10, &mut PacketReader::new(&whole)).map_or_else(|| plain.clone(), |t| of_tag(&t))
        }
        t => t.to_plain(),
    }
}

fn of_tag(t: &Tag) -> String {
    match t {
        Tag::List(l) => l.iter().map(of_tag).collect(),
        Tag::Compound(c) => of_compound(c),
        t => super::server_state::component(t).to_plain(),
    }
}

fn of_compound(c: &Compound) -> String {
    let list = |name: &str| match c.get(name) {
        Some(Tag::List(l)) => l.iter().map(of_tag).collect(),
        _ => Vec::new(),
    };
    let word = |name: &str| c.get(name).and_then(Tag::as_str);
    // Lists of different things keep the simple ones under an empty name.
    let mut out = match (c.get(""), word("text"), word("translate")) {
        (Some(t), ..) => of_tag(t),
        (_, Some(s), _) => s.to_string(),
        (.., Some(key)) => translated(key, word("fallback"), &list("with")),
        _ => String::new(),
    };
    out.extend(list("extra"));
    out
}

/// `TranslatableContents.decompose`
fn translated(key: &str, fallback: Option<&str>, args: &[String]) -> String {
    let known = atomic_world::vdata::require("english")[key].as_str();
    let form = known.or(fallback).unwrap_or(key);
    // A form with something wrong in it is shown as it is.
    fill(form, args).unwrap_or_else(|| form.to_string())
}

/// Puts the arguments into `%s`, `%2$s` and so on. `None` when one is missing or it is no such form.
fn fill(form: &str, args: &[String]) -> Option<String> {
    let mut out = String::new();
    let mut rest = form;
    let mut next = 0;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        if let Some(after) = after.strip_prefix('%') {
            out.push('%');
            rest = after;
            continue;
        }
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let (which, after) = if digits > 0 {
            (after[..digits].parse::<usize>().ok()?.checked_sub(1)?, after[digits..].strip_prefix('$')?)
        } else {
            next += 1;
            (next - 1, after)
        };
        rest = after.strip_prefix('s')?;
        out.push_str(args.get(which)?);
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deaths() {
        let zombie = || Text::tr("entity.minecraft.zombie", vec![]);
        let me = || Text::lit("Steve").suggest("/tell Steve ");
        assert_eq!(english(&Text::tr("death.attack.mob", vec![me(), zombie()])), "Steve was slain by Zombie");
        let sword = Text::tr("chat.square_brackets", vec![Text::lit("100% %s")]);
        assert_eq!(
            english(&Text::tr("death.attack.mob.item", vec![me(), zombie(), sword])),
            "Steve was slain by Zombie using [100% %s]"
        );
    }

    #[test]
    fn every_death_is_known() {
        for &(kind, ..) in super::super::damage_data::DAMAGE_SEMANTICS.iter() {
            // Its message has a name of its own.
            let more = if kind == "bad_respawn_point" { ".message" } else { "" };
            let key = format!("death.attack.{}{more}", super::super::death::message_id(kind));
            assert_ne!(english(&Text::tr(&key, vec![Text::lit("a"), Text::lit("b"), Text::lit("c")])), key);
        }
    }

    #[test]
    fn commands() {
        let wrong = super::super::commands::syntax_error(Text::tr("command.unknown.argument", vec![]), "world nope", 6);
        assert_eq!(english(&wrong), "Incorrect argument for command\nworld nope<--[HERE]");
        assert_eq!(english(&Text::tr("argument.range.empty", vec![])), "Expected value or range of values");
        assert_eq!(
            english(&Text::tr("argument.integer.low", vec![Text::arg(1), Text::arg(-3)])),
            "Integer must not be less than 1, found -3"
        );
    }

    #[test]
    fn names_written_as_components() {
        let name = |s: &str| english(&super::super::cmd_more::shown_name(s));
        assert_eq!(name("{translate:\"entity.minecraft.pig\",extra:[{text:\"!\"},{text:\"?\"}]}"), "Pig!?");
        assert_eq!(name("{translate:\"chat.square_brackets\",with:[{translate:\"entity.minecraft.pig\"}]}"), "[Pig]");
        assert_eq!(name("{translate:\"my.pack\",fallback:\"%2$s, %1$s\",with:[\"a\",\"b\"]}"), "b, a");
        assert_eq!(name("{text:\"Bob\"}"), "Bob");
    }

    #[test]
    fn what_is_not_known_stays() {
        assert_eq!(english(&Text::tr("my.pack", vec![Text::lit("a")])), "my.pack");
        assert_eq!(fill("50%", &[]), None);
        assert_eq!(fill("%s", &[]), None);
        assert_eq!(fill("%0$s", &["a".into()]), None);
        assert_eq!(fill("%d", &["a".into()]), None);
        assert_eq!(fill("100%% %2$s %s", &["a".into(), "b".into()]).as_deref(), Some("100% b a"));
    }
}
