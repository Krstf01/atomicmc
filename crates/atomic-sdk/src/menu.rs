use crate::rt::{MenuHandlers, ask, handlers, tell};
use crate::{Click, Item, Player, PlayerId, Result, Text};
use atomic_plugin_api::Request;
use std::rc::Rc;

/// A chest screen whose items are buttons. Nobody can take or put in items while it is open, neither in the menu
/// nor in their own inventory.
///
/// ```
/// # use atomic_sdk::prelude::*;
/// # fn show(player: &Player) -> Result<()> {
/// Menu::new("Where to?")
///     .rows(1)
///     .button(4, Item::new("compass").name("Survival"), |click| {
///         click.menu.close();
///         click.player.transfer("survival");
///     })
///     .show(player)?;
/// # Ok(())
/// # }
/// ```
#[must_use = "a menu only opens with `.show(player)`"]
pub struct Menu {
    title: Text,
    rows: u8,
    items: Vec<(u16, Item)>,
    handlers: MenuHandlers,
}

impl Menu {
    pub fn new(title: impl Into<Text>) -> Self {
        Self { title: title.into(), rows: 3, items: Vec::new(), handlers: MenuHandlers::default() }
    }

    /// Rows of nine slots, from 1 to 6. Three unless it is set.
    pub fn rows(mut self, rows: u8) -> Self {
        self.rows = rows.clamp(1, 6);
        self
    }

    /// An item that does nothing. Slots count from 0 at the top left.
    pub fn item(mut self, slot: u16, item: Item) -> Self {
        self.items.push((slot, item));
        self
    }

    /// An item that does something when it is clicked. Clicks arrive one after the other, also when somebody clicks
    /// very fast.
    pub fn button(mut self, slot: u16, item: Item, on_click: impl Fn(&MenuClick) + 'static) -> Self {
        self.items.push((slot, item));
        self.handlers.slots.insert(slot, Rc::new(on_click));
        self
    }

    /// Runs when the menu is gone, however that came about.
    pub fn on_close(mut self, closed: impl Fn(PlayerId) + 'static) -> Self {
        self.handlers.closed = Some(Rc::new(closed));
        self
    }

    /// Open it. What the player had open before is closed.
    pub fn show(self, player: &Player) -> Result<OpenMenu> {
        let mut items = vec![None; self.rows as usize * 9];
        for (slot, item) in self.items {
            match items.get_mut(slot as usize) {
                Some(place) => *place = Some(item),
                None => return crate::fail(format!("Slot {slot} does not fit into {} rows", self.rows)),
            }
        }
        let id = ask(&Request::OpenMenu { player: player.id, title: self.title, rows: self.rows, items })?;
        handlers(|h| h.menus.insert(id, self.handlers));
        Ok(OpenMenu { id })
    }
}

/// A menu on somebody's screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenMenu {
    pub(crate) id: u64,
}

impl OpenMenu {
    /// Show something else in a slot. What a click on it does stays the same.
    pub fn set(&self, slot: u16, item: Option<Item>) {
        tell(&Request::UpdateMenu { menu: self.id, items: vec![(slot, item)] });
    }

    pub fn close(&self) {
        tell(&Request::CloseMenu { menu: self.id });
    }
}

/// Somebody clicked a button.
#[derive(Clone, Debug)]
pub struct MenuClick {
    pub menu: OpenMenu,
    pub player: Player,
    pub slot: u16,
    pub click: Click,
}
