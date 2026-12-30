//! Beyond this Instance, for plugins that are installed for the Network or a Service. A plugin of a Service only
//! reaches the Instances of its Service. For a plugin of an Instance all of this fails with
//! [`Forbidden`](crate::ErrorCode::Forbidden).
//!
//! Each Instance has a copy of the plugin of its own. To do something in another Instance, [`send`] a message to the
//! copy there, which uses the same functions as it does here.

use crate::rt::ask;
use crate::{Arrived, InstanceInfo, Operation, Player, Result};
use atomic_plugin_api::Request;
pub use atomic_plugin_api::Located;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// All Instances within reach, whether they are awake or not.
pub fn instances() -> Result<Vec<InstanceInfo>> {
    ask(&Request::Instances)
}

/// Everybody within reach, and where they are.
pub fn players() -> Result<Vec<Located>> {
    ask(&Request::NetworkPlayers)
}

/// Send players of this Instance to a Service or an Instance together. A Service chooses once for all of them, so they end
/// up in the same Instance, and nobody goes if there is no room for everybody. The result says for each player how it
/// went, in the same order. A plugin of an Instance can do this too, for its destinations under `transfers`. Since 1.5.
pub fn transfer_all<'a>(players: impl IntoIterator<Item = &'a Player>, destination: &str) -> Operation<Vec<Arrived>> {
    let players = players.into_iter().map(|p| p.id).collect();
    Operation::start(&Request::TransferGroup { players, destination: destination.into() })
}

/// Tell the copy of this plugin in another Instance, which hears it through
/// [`on_message`](crate::App::on_message). `.await` the answer in [`spawn`](crate::spawn), or drop it. Fails with
/// [`Unavailable`](crate::ErrorCode::Unavailable) when that Instance sleeps.
pub fn send<T: Serialize, R: DeserializeOwned>(instance: &str, topic: &str, payload: &T) -> Operation<R> {
    match serde_json::to_value(payload) {
        Ok(payload) => {
            Operation::start(&Request::SendMessage { instance: instance.into(), topic: topic.into(), payload })
        }
        Err(e) => Operation::failed(e.into()),
    }
}
