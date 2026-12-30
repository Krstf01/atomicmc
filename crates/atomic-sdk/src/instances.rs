//! Make Instances while the server runs, and take them away again: an arena for each match, an island for each player.
//! For plugins that are installed for the Network or a Service. A plugin of a Service can only do this in its Service, and
//! for a plugin of an Instance all of this fails with [`Forbidden`](crate::ErrorCode::Forbidden). Since 1.5.
//!
//! A new Instance is made out of a Template, a folder in `templates/` that looks like that of an Instance. Nothing in the
//! configuration of the server changes. What the server made for a plugin, only plugins reset and retire; for Instances of
//! the configuration that fails with `Forbidden`.
//!
//! ```
//! # use atomic_sdk::prelude::*;
//! # fn f(players: Vec<Player>) {
//! spawn(async move {
//!     match instances::create(NewInstance::new("bedwars", "lighthouse")).await {
//!         Ok(arena) => drop(network::transfer_all(&players, &arena.address()).await),
//!         Err(e) => error!("No arena: {e}"),
//!     }
//! });
//! # }
//! ```

use crate::rt::ask;
use crate::{InstanceInfo, NewInstance, Operation, Result};
use atomic_plugin_api::Request;

/// Make an Instance. It sleeps until the first player comes, and is there for [`transfer`](crate::PlayerExt::transfer) once
/// this is done. Fails with `Gone` if there is no such Service or Template, with `Invalid` if the name is taken, and with
/// `Busy` if too many are being made.
pub fn create(new: NewInstance) -> Operation<InstanceInfo> {
    Operation::start(&Request::CreateInstance { new, now: false })
}

/// Make an Instance as it was in the beginning. Its players go to the entry Service first. The new one has the same
/// address and nothing else of the old one: what plugins kept in memory is gone, too. If the Template has a mistake, this
/// fails with `Failed` and the Instance stays as it is.
pub fn reset(instance: &str) -> Operation<InstanceInfo> {
    Operation::start(&Request::ResetInstance { instance: instance.into(), now: false })
}

/// Take an Instance away. From this moment nobody can go there; its players go to the entry Service. This is done once all
/// of them have left. Of one that is [`persistent`](NewInstance::persistent), the folder is kept in
/// `state/removed/instances`.
pub fn retire(instance: &str) -> Operation<()> {
    Operation::start(&Request::RetireInstance { instance: instance.into(), now: false })
}

/// Like [`create`], for a [`job`](crate::App::job) or a [`router`](crate::App::router), which can wait for it.
pub fn create_now(new: NewInstance) -> Result<InstanceInfo> {
    ask(&Request::CreateInstance { new, now: true })
}

/// Like [`reset`], for a job.
pub fn reset_now(instance: &str) -> Result<InstanceInfo> {
    ask(&Request::ResetInstance { instance: instance.into(), now: true })
}

/// Like [`retire`], for a job.
pub fn retire_now(instance: &str) -> Result<()> {
    ask(&Request::RetireInstance { instance: instance.into(), now: true })
}
