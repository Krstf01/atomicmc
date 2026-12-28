//! A shop with a menu. It pays with the wallet of the economy plugin.

use atomic_sdk::prelude::*;
use atomic_sdk::fail;
use economy_api::{BALANCE, Change, DEPOSIT, WITHDRAW, money};
use std::rc::Rc;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    title: String,
    offers: Vec<Offer>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    item: String,
    #[serde(default = "one")]
    count: u32,
    price: u64,
    /// Shown instead of the name of the item.
    name: Option<String>,
}

fn one() -> u32 {
    1
}

impl Default for Config {
    fn default() -> Self {
        let offer = |item: &str, count, price| Offer { item: item.into(), count, price, name: None };
        Self { title: "Shop".into(), offers: vec![offer("bread", 8, 10), offer("iron_pickaxe", 1, 45), offer("diamond", 1, 80)] }
    }
}

impl Offer {
    /// What the player gets.
    fn goods(&self) -> Item {
        Item::new(&self.item).count(self.count)
    }

    /// What stands in the menu.
    fn sign(&self) -> Item {
        let sign = self.goods().lore([Text::new(money(self.price)).gold(), Text::new("Click to buy").gray()]);
        match &self.name {
            Some(name) => sign.name(Text::new(name).white()),
            None => sign,
        }
    }

    /// Gives back how much money is left. Everything happens within one click, so a second one finds the money and the
    /// room as the first one left them.
    fn buy(&self, player: &Player) -> Result<u64> {
        let goods = self.goods();
        if player.fits(&goods)? < goods.count {
            return fail("Your inventory is full. Nothing was bought");
        }
        let change = Change { player: player.id, amount: self.price };
        let left = WITHDRAW.call(&change)?;
        let refund = match player.give(goods) {
            Ok(0) => None,
            // It fitted a moment ago. Should that ever be wrong, nobody pays for what they did not get.
            Ok(missing) => Some(self.price * u64::from(missing) / u64::from(self.count)),
            Err(_) => Some(self.price),
        };
        if let Some(amount) = refund.filter(|r| *r > 0) {
            DEPOSIT.call(&Change { amount, ..change })?;
            return fail(format!("Not everything fitted. You got {} back", money(amount)));
        }
        player.sound("entity.experience_orb.pickup");
        player.action_bar(Text::new(format!("Bought for {}. You have {} left", money(self.price), money(left))).green());
        Ok(left)
    }
}

/// Shows in the last slot what the player has left.
fn wallet(has: u64) -> Item {
    Item::new("gold_nugget").name(Text::new(format!("You have {}", money(has))).gold())
}

fn open(config: &Config, player: &Player) -> Result<()> {
    let has = BALANCE.call(&player.id)?;
    let rows = (config.offers.len() + 1).div_ceil(9) as u8;
    let last = u16::from(rows) * 9 - 1;
    let mut menu = Menu::new(&config.title).rows(rows).item(last, wallet(has));
    for (slot, offer) in config.offers.iter().enumerate() {
        let sold = offer.clone();
        menu = menu.button(slot as u16, offer.sign(), move |click| {
            match sold.buy(&click.player) {
                Ok(left) => click.menu.set(last, Some(wallet(left))),
                Err(e) => {
                    click.player.sound("block.note_block.bass");
                    click.player.action_bar(Text::new(e.message).red());
                }
            }
        });
    }
    menu.show(player)?;
    Ok(())
}

fn setup(app: &mut App) -> Result<()> {
    let config: Config = app.config()?;
    if config.offers.is_empty() || config.offers.len() > 53 {
        return fail("offers: a shop has 1 to 53 of them");
    }
    if let Some(bad) = config.offers.iter().find(|o| o.count == 0 || o.count > 64) {
        return fail(format!("offers: {} has the count {}. It has to be 1 to 64", bad.item, bad.count));
    }
    let config = Rc::new(config);
    app.permission("shop.use", "Buy in the shop", Access::Everyone);
    app.command("shop").about("Buy something").permission("shop.use").run(move |cx, ()| open(&config, &cx.player));
    Ok(())
}

atomic_sdk::plugin!(setup);
