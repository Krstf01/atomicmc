//! Gives everybody a compass that opens a menu of destinations. The owner of the server says under `transfers` where
//! it may send players.

use atomic_sdk::prelude::*;
use atomic_sdk::fail;
use std::rc::Rc;

/// Marks our compass, so that others keep working.
const MARK: (&str, &str) = ("lobby-compass", "menu");

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    title: String,
    /// Slot of the hotbar for the compass.
    slot: u8,
    destinations: Vec<Destination>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Destination {
    /// A Service such as `survival`, or an Instance such as `survival/main`.
    to: String,
    name: String,
    #[serde(default = "grass")]
    item: String,
    #[serde(default)]
    description: Vec<String>,
}

fn grass() -> String {
    "grass_block".into()
}

impl Default for Config {
    fn default() -> Self {
        Self { title: "Where to?".into(), slot: 4, destinations: Vec::new() }
    }
}

fn compass(config: &Config) -> Item {
    Item::new("compass")
        .name(Text::new(&config.title).gold().bold())
        .lore([Text::new("Use it to travel").gray()])
        .with_data(MARK.0, MARK.1)
}

fn is_ours(item: &Item) -> bool {
    item.data(MARK.0) == Some(MARK.1)
}

/// Put the compass where it belongs, unless the player has it already.
fn equip(config: &Config, player: &Player) -> Result<()> {
    let inventory = player.inventory()?;
    if inventory.iter().flatten().any(is_ours) {
        return Ok(());
    }
    if inventory[usize::from(config.slot)].is_none() {
        return player.set_slot(config.slot, Some(compass(config)));
    }
    // Somebody keeps something else there.
    player.give(compass(config)).map(|_| ())
}

fn open(config: &Config, player: &Player) -> Result<()> {
    let count = config.destinations.len();
    let mut menu = Menu::new(&config.title).rows(count.div_ceil(9).clamp(1, 6) as u8);
    // A few destinations stand in the middle of the row, with gaps between them.
    let place = |i: usize| if count <= 4 { 4 + 2 * i as u16 - (count as u16 - 1) } else { i as u16 };
    for (i, to) in config.destinations.iter().cloned().enumerate() {
        let lore: Vec<Text> = to.description.iter().map(|l| Text::new(l).gray()).collect();
        let sign = Item::new(&to.item).name(Text::new(&to.name).green()).lore(lore);
        menu = menu.button(place(i), sign, move |click| {
            click.menu.close();
            let (player, to) = (click.player.clone(), to.clone());
            spawn(async move {
                player.action_bar(Text::new(format!("Off to {} …", to.name)).yellow());
                // After Ok the player is somewhere else, and this Instance has nothing more to say to them.
                if let Err(why) = player.transfer(&to.to).await {
                    player.tell(Text::new(format!("{}: {why}", to.name)).red());
                }
            });
        });
    }
    menu.show(player).map(|_| ())
}

fn setup(app: &mut App) -> Result<()> {
    let config: Config = app.config()?;
    if config.destinations.is_empty() || config.destinations.len() > 54 {
        return fail("destinations: a menu has 1 to 54 of them");
    }
    if config.slot > 8 {
        return fail("slot: the hotbar has the slots 0 to 8");
    }
    let config = Rc::new(config);

    let c = config.clone();
    app.after::<PlayerJoin>(move |e| {
        if let Err(error) = equip(&c, &e.player) {
            warn!("{} got no compass: {error}", e.player.name);
        }
    });
    let c = config.clone();
    app.after::<PlayerRespawn>(move |e| {
        let _ = equip(&c, &e.player);
    });
    app.before::<ItemUse>(move |e| {
        if is_ours(&e.item) {
            e.deny_silently();
            if let Err(error) = open(&config, &e.player) {
                error!("The menu did not open: {error}");
            }
        }
    });
    app.before::<ItemDrop>(|e| {
        if is_ours(&e.item) {
            e.deny("You will need that");
        }
    });
    Ok(())
}

atomic_sdk::plugin!(setup);
