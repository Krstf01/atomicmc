//! What the economy plugin offers to other plugins. Depend on this crate, install `economy` on the Network, and call:
//!
//! ```
//! use atomic_sdk::prelude::*;
//! use economy_api::{Change, WITHDRAW};
//!
//! fn charge(player: &Player, price: u64) -> Result<()> {
//!     let left = WITHDRAW.call(&Change { player: player.id, amount: price })?;
//!     player.tell(format!("You have {left} left"));
//!     Ok(())
//! }
//! ```
//!
//! Everybody can ask for a balance. `withdraw` and `deposit` only work for plugins the owner of the server lists under
//! `wallets` in the configuration of `economy`.

use atomic_sdk::prelude::*;

/// The name of the plugin in `plugins = [...]`.
pub const PLUGIN: &str = "economy";

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Change {
    pub player: PlayerId,
    pub amount: u64,
}

/// The money of a player. Whoever has never had any has the starting balance.
pub const BALANCE: Export<PlayerId, u64> = Export::new(PLUGIN, "balance");

/// The money of several players at once, in the same order.
pub const BALANCES: Export<Vec<PlayerId>, Vec<u64>> = Export::new(PLUGIN, "balances");

/// Take money. Gives back what is left, or fails and takes nothing when there is not enough.
pub const WITHDRAW: Export<Change, u64> = Export::new(PLUGIN, "withdraw");

/// Give money. Gives back the new balance.
pub const DEPOSIT: Export<Change, u64> = Export::new(PLUGIN, "deposit");

/// A price as people read it, such as `$1,250`.
pub fn money(amount: u64) -> String {
    let digits = amount.to_string();
    let mut out = String::from("$");
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn money_has_commas() {
        let shown = [0, 999, 1000, 1_234_567].map(super::money);
        assert_eq!(shown, ["$0", "$999", "$1,000", "$1,234,567"]);
    }
}
