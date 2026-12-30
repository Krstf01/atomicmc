//! Menus and sidebars of plugins.

use super::copies::MenuOwner;
use super::{gone, values};
use crate::tenant::{TenantInner, TenantRuntime};
use crate::vanilla::menus::Kind;
use atomic_plugin_api::{Call, Click, Error, ErrorCode, Item, PlayerId};
use atomic_protocol::ids::play_cb;
use atomic_protocol::items::ItemStack;
use atomic_protocol::text::Text;
use atomic_protocol::types::{PacketWriter, build_packet};
use bytes::Bytes;

/// Clients need a name for the list. Nobody else can have one with a space.
const OBJECTIVE: &str = "atomic sidebar";

/// The sidebar a client shows at the moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Sidebar {
    /// Name of the plugin that shows it.
    pub(super) plugin: String,
    title: Text,
    lines: Vec<Text>,
}

impl Sidebar {
    pub(super) fn new(plugin: &str, title: Text, lines: Vec<Text>) -> Self {
        Self { plugin: plugin.into(), title, lines }
    }
}

fn show(item: Option<&Item>) -> Result<ItemStack, Error> {
    let Some(item) = item else { return Ok(ItemStack::EMPTY) };
    let stack = values::stack(item)?;
    Ok(ItemStack { count: item.count.clamp(1, 99) as u8, ..stack })
}

impl TenantRuntime {
    pub(super) fn open_plugin_menu(
        &self, g: &mut TenantInner, plugin: usize, eid: i32, title: &atomic_plugin_api::Text, rows: u8, items: &[Option<Item>],
    ) -> Result<u64, Error> {
        let slots = usize::from(rows) * 9;
        if !(1..=6).contains(&rows) || items.len() > slots {
            return Err(Error::new(ErrorCode::Invalid, "A menu has 1 to 6 rows of nine slots, and no more items than that"));
        }
        if g.players[&eid].vitals.is_dead {
            return Err(Error::new(ErrorCode::Unavailable, "The player is dead"));
        }
        let mut stacks = items.iter().map(|i| show(i.as_ref())).collect::<Result<Vec<_>, _>>()?;
        stacks.resize(slots, ItemStack::EMPTY);
        let c = g.plugins.as_mut().ok_or_else(|| gone("No plugins"))?;
        let menu = c.number();
        c.menus.insert(menu, MenuOwner { plugin, eid });
        self.open_menu(g, eid, Kind::Buttons { menu, items: stacks }, &values::text(title));
        Ok(menu)
    }

    /// The player who has this menu of this plugin on the screen.
    fn menu_owner(g: &TenantInner, plugin: usize, menu: u64) -> Result<i32, Error> {
        let owner = g.plugins.as_ref().and_then(|c| c.menus.get(&menu)).filter(|m| m.plugin == plugin);
        owner.map(|m| m.eid).ok_or_else(|| gone("The menu is closed"))
    }

    pub(super) fn update_plugin_menu(
        &self, g: &mut TenantInner, plugin: usize, menu: u64, items: &[(u16, Option<Item>)],
    ) -> Result<(), Error> {
        let eid = Self::menu_owner(g, plugin, menu)?;
        let new = items.iter().map(|(slot, item)| Ok((*slot, show(item.as_ref())?))).collect::<Result<Vec<_>, Error>>()?;
        let open = g.players.get_mut(&eid).and_then(|p| p.menu.as_mut()).map(|m| &mut m.kind);
        let Some(Kind::Buttons { items, .. }) = open else { return Err(gone("The menu is closed")) };
        for (slot, stack) in new {
            let place = items.get_mut(usize::from(slot));
            *place.ok_or_else(|| Error::new(ErrorCode::Invalid, format!("The menu has no slot {slot}")))? = stack;
        }
        Ok(())
    }

    pub(super) fn close_plugin_menu(&self, g: &mut TenantInner, plugin: usize, menu: u64) -> Result<(), Error> {
        let eid = Self::menu_owner(g, plugin, menu)?;
        self.close_menu(g, eid, true, false);
        Ok(())
    }

    pub(super) fn close_menus_of(&self, g: &mut TenantInner, plugin: usize) {
        let all = g.plugins.iter().flat_map(|c| &c.menus).filter(|m| m.1.plugin == plugin).map(|m| m.1.eid);
        all.collect::<Vec<_>>().into_iter().for_each(|eid| self.close_menu(g, eid, true, false));
    }

    /// The screen with this menu is gone. The plugin hears of it in the next tick, because it may be the one that
    /// closed it just now.
    pub(crate) fn plugin_menu_closed(&self, g: &mut TenantInner, eid: i32, menu: u64) {
        let Some(owner) = g.plugins.as_mut().and_then(|c| c.menus.remove(&menu)) else { return };
        let Some(player) = g.players.get(&eid).map(|p| PlayerId(p.uuid)) else { return };
        self.tell_later(g, owner.plugin, Call::MenuClosed { menu, player });
    }

    pub(crate) fn plugin_menu_clicked(&self, g: &mut TenantInner, eid: i32, menu: u64, slot: i16, button: i8, mode: i32) {
        let Some(plugin) = g.plugins.as_ref().and_then(|c| c.menus.get(&menu)).map(|m| m.plugin) else { return };
        let Some(player) = Self::plugin_player(g, eid) else { return };
        let click = match (mode, button) {
            (0, 0) => Click::Left,
            (0, 1) => Click::Right,
            (1, 0) => Click::ShiftLeft,
            (1, 1) => Click::ShiftRight,
            _ => Click::Other,
        };
        self.tell_plugin(g, plugin, &Call::MenuClick { menu, player, slot: slot as u16, click });
    }

    /// Show a list at the edge of the screen, or take it away. Only what is different is sent.
    pub(crate) fn show_sidebar(&self, g: &mut TenantInner, eid: i32, new: Option<Sidebar>) {
        let comp = self.compression;
        let Some(p) = g.players.get_mut(&eid) else { return };
        let old = std::mem::replace(&mut p.sidebar, new.map(Box::new));
        let tx = p.tx.clone();
        let send = |packet: Bytes| {
            let _ = tx.try_send(packet);
        };
        match (&old, &p.sidebar) {
            (None, None) => {}
            (Some(_), None) => {
                send(objective(1, &Text::lit(""), comp));
                // What /scoreboard shows there comes back.
                g.scoreboard.sidebar_packet(comp).into_iter().for_each(send);
            }
            (old, Some(new)) => {
                match old {
                    None => {
                        send(objective(0, &new.title, comp));
                        send(build_packet(play_cb::SET_DISPLAY_OBJECTIVE, comp, |w| {
                            w.write_varint(1);
                            w.write_str(OBJECTIVE);
                        }));
                    }
                    Some(old) if old.title != new.title => send(objective(2, &new.title, comp)),
                    _ => {}
                }
                let before = old.as_ref().map_or(&[][..], |o| &o.lines[..]);
                for (i, line) in new.lines.iter().enumerate().filter(|(i, l)| before.get(*i) != Some(l)) {
                    send(score(i, line, comp));
                }
                for i in new.lines.len()..before.len() {
                    send(build_packet(play_cb::RESET_SCORE, comp, |w| {
                        w.write_str(&owner(i));
                        w.write_bool(true);
                        w.write_str(OBJECTIVE);
                    }));
                }
            }
        }
    }
}

fn owner(line: usize) -> String {
    format!("line {line}")
}

fn blank(w: &mut PacketWriter) {
    w.write_bool(true);
    w.write_varint(0);
}

/// 0 makes it, 1 takes it away, 2 changes the title.
fn objective(method: u8, title: &Text, comp: Option<usize>) -> Bytes {
    build_packet(play_cb::SET_OBJECTIVE, comp, |w| {
        w.write_str(OBJECTIVE);
        w.write_u8(method);
        if method != 1 {
            title.write_nbt(w);
            w.write_varint(0);
            blank(w);
        }
    })
}

/// The client sorts by score, the highest on top.
fn score(line: usize, text: &Text, comp: Option<usize>) -> Bytes {
    build_packet(play_cb::SET_SCORE, comp, |w| {
        w.write_str(&owner(line));
        w.write_str(OBJECTIVE);
        w.write_varint(15 - line as i32);
        w.write_bool(true);
        text.write_nbt(w);
        blank(w);
    })
}
