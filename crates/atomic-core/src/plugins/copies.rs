//! The copies of the plugins in one Instance, and what they get to hear.

use super::engine::{self, Crash};
use super::serve::InWorld;
use super::{Letter, Plugin, PluginConfig, Set, Trace, gone};
use crate::commands::typed::Spec;
use crate::layout::Layout;
use crate::tenant::{TenantInner, TenantRuntime};
use atomic_plugin_api::{
    ArgValue, Call, Caller, Error, ErrorCode, Event, EventKind, EventReply, Phase, Player, Registration, Setup, Suggestion,
};
use atomic_protocol::packets::encode_system_chat_text;
use atomic_protocol::text::Text;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What a handler in the game may take. A tick has 50 ms; this only stops what would never end.
pub const GAME_LIMIT: Duration = Duration::from_millis(250);
pub const SETUP_LIMIT: Duration = Duration::from_secs(5);
/// From here on the log says that a handler is slow.
const SLOW: Duration = Duration::from_millis(20);
/// A copy that crashes this often within a minute stays off.
const CRASHES: usize = 3;

pub struct Installed {
    pub plugin: Arc<Plugin>,
    pub registration: Registration,
    /// Taken out while it runs, so it cannot be called again by what it causes.
    copy: Option<Box<engine::Copy>>,
    /// Timers and the tick they are due.
    timers: Vec<(u32, u32, u64)>,
    crashes: Vec<Instant>,
    pub off: bool,
    warned: Option<Instant>,
}

/// A player's open menu.
pub struct MenuOwner {
    pub plugin: usize,
    pub eid: i32,
}

enum Later {
    One(usize, Call),
    Everybody(Event),
}

pub struct Copies {
    set: Arc<Set>,
    pub installed: Vec<Installed>,
    /// Those of the server and of all plugins.
    pub commands: Vec<Spec>,
    before: u32,
    after: u32,
    /// Ticks of the Instance since it woke, also while the game is frozen.
    clock: u64,
    next: u64,
    /// When, for whom, and the number of the operation.
    waits: Vec<(u64, usize, u64)>,
    pub jobs: BTreeMap<u64, usize>,
    pub menus: BTreeMap<u64, MenuOwner>,
    /// What plugins hear at the beginning of the next tick, when whatever caused it is over.
    later: Vec<Later>,
    /// Damage or an explosion is being decided, in the middle of the game's own work.
    pub deciding: bool,
    /// Ranks and rules as the command trees of the players have them.
    pub epoch: u64,
}

fn bit(kind: EventKind) -> u32 {
    1 << kind as u32
}

impl Copies {
    pub fn new(network: bool) -> Self {
        Self {
            set: Arc::default(),
            installed: Vec::new(),
            commands: crate::commands::builtin::commands(network),
            before: 0,
            after: 0,
            clock: 0,
            next: 0,
            waits: Vec::new(),
            jobs: BTreeMap::new(),
            menus: BTreeMap::new(),
            later: Vec::new(),
            deciding: false,
            epoch: 0,
        }
    }

    pub fn hears(&self, kind: EventKind, phase: Phase) -> bool {
        let all = if phase == Phase::Before { self.before } else { self.after };
        all & bit(kind) != 0
    }

    pub fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub fn wait(&mut self, plugin: usize, ticks: u32) -> u64 {
        let op = self.number();
        self.waits.push((self.clock + u64::from(ticks.max(1)), plugin, op));
        op
    }

    fn listeners(&self, kind: EventKind, phase: Phase) -> Vec<usize> {
        let hears = |r: &Registration| r.events.iter().any(|s| s.event == kind && s.phase == phase);
        self.installed.iter().enumerate().filter(|(_, p)| !p.off && hears(&p.registration)).map(|(i, _)| i).collect()
    }

    /// Plugins have other places in the list now: `moves` has the new one of each, or `None` if it is gone, and with it
    /// whatever it waited for.
    fn follow(&mut self, moves: &[Option<usize>]) {
        let to = |index: &mut usize| match moves.get(*index).copied().flatten() {
            Some(new) => {
                *index = new;
                true
            }
            None => false,
        };
        self.waits.retain_mut(|w| to(&mut w.1));
        self.jobs.retain(|_, plugin| to(plugin));
        self.menus.retain(|_, menu| to(&mut menu.plugin));
        self.later.retain_mut(|l| match l {
            Later::One(index, _) => to(index),
            Later::Everybody(_) => true,
        });
    }

    fn listen(&mut self) {
        (self.before, self.after) = (0, 0);
        for s in self.installed.iter().filter(|p| !p.off).flat_map(|p| &p.registration.events) {
            *(if s.phase == Phase::Before { &mut self.before } else { &mut self.after }) |= bit(s.event);
        }
    }
}

/// Whether what a plugin registered can be taken as it is.
pub(super) fn check(index: usize, registration: &Registration, commands: &mut Vec<Spec>) -> Result<(), String> {
    for s in &registration.events {
        if !s.event.has(s.phase) {
            return Err(format!("it listens to {:?} {:?} it happens, which does not exist", s.event, s.phase));
        }
    }
    if let Some(p) = registration.permissions.iter().find(|p| !crate::permissions::valid_permission(&p.name)) {
        return Err(format!("{:?} is no permission. Use lower case words with dots, such as shop.buy", p.name));
    }
    for command in &registration.commands {
        for spec in Spec::of_plugin(index, command)? {
            let vanilla = crate::vanilla::brigadier::roots(true).any(|r| r == spec.name);
            let ours = crate::commands::builtin::RESERVED.contains(&spec.name.as_str());
            if vanilla || ours {
                return Err(format!("/{} is a command of the server already", spec.name));
            }
            if commands.iter().any(|c| c.name == spec.name) {
                return Err(format!("another plugin has the command /{} already", spec.name));
            }
            commands.push(spec);
        }
    }
    Ok(())
}

pub(super) fn setup_message(plugin: &Plugin, place: &crate::permissions::Place, background: bool) -> Vec<u8> {
    let instance = atomic_plugin_api::InstanceName { service: place.service.clone(), instance: place.instance.clone() };
    let config = &plugin.config;
    let setup = Setup { plugin: config.name.clone(), scope: config.scope, instance, config: config.config.clone(), background };
    serde_json::to_vec(&Call::Setup(setup)).expect("plain data")
}

fn describe(call: &Call) -> String {
    match call {
        Call::Setup(_) => "setup".into(),
        Call::Event { phase, event } => format!("{phase:?} {:?}", event.kind()).to_lowercase(),
        Call::Command { handler, .. } => format!("command {handler}"),
        Call::Suggest { .. } => "suggestions".into(),
        Call::Complete { op, .. } => format!("operation {op}"),
        Call::Timer { id } => format!("timer {id}"),
        Call::Job { name, .. } => format!("job {name}"),
        Call::Export { name, .. } => format!("export {name}"),
        Call::Message { topic, .. } => format!("message {topic}"),
        Call::MenuClick { .. } => "menu click".into(),
        Call::MenuClosed { .. } => "menu closed".into(),
        Call::Stop => "stop".into(),
    }
}

impl TenantInner {
    /// For tests: the numbers of the jobs under way.
    pub fn jobs(&self) -> Vec<u64> {
        self.plugins.iter().flat_map(|c| c.jobs.keys().copied()).collect()
    }
}

impl TenantRuntime {
    /// Give one plugin a message. `None` when it cannot hear it: it is off, or it is running already because this is
    /// something it caused itself.
    fn call(&self, g: &mut TenantInner, index: usize, call: &Call, limit: Duration) -> Option<Result<Value, Error>> {
        let home = self.home.as_ref()?;
        let copies = g.plugins.as_mut()?;
        let one = copies.installed.get_mut(index).filter(|p| !p.off)?;
        let plugin = one.plugin.clone();
        let message = serde_json::to_vec(call).ok()?;
        let mut copy = one.copy.take()?;
        let begun = Instant::now();
        let mut desk = InWorld { rt: self, g, plugin: index };
        let result = copy.call(&mut desk, &message, limit);
        let took = begun.elapsed();
        let place = home.place();
        home.layout.plugins.trace(|| Trace {
            plugin: plugin.config.name.clone(),
            scope: plugin.config.scope,
            instance: place.address(),
            what: describe(call),
            thread: std::thread::current().name().unwrap_or("").into(),
            us: took.as_micros() as u64,
            outcome: match &result {
                Ok(Ok(v)) => v.to_string(),
                Ok(Err(e)) => format!("error: {e}"),
                Err(e) => format!("crash: {}", e.0),
            },
        });
        let one = g.plugins.as_mut()?.installed.get_mut(index)?;
        match result {
            Ok(result) => {
                one.copy = Some(copy);
                if took > SLOW && one.warned.is_none_or(|w| w.elapsed() > Duration::from_secs(60)) {
                    one.warned = Some(Instant::now());
                    tracing::warn!(
                        instance = place.address(),
                        "[{}] {} took {} ms. The game stands still meanwhile; move long work into a job",
                        plugin.config.name, describe(call), took.as_millis()
                    );
                }
                Some(result)
            }
            Err(crash) => {
                drop(copy);
                self.crashed(g, index, &describe(call), &crash);
                Some(Err(Error::new(ErrorCode::Failed, format!("The plugin {} crashed", plugin.config.name))))
            }
        }
    }

    /// Say what happened and start the copy again, unless that has been in vain.
    fn crashed(&self, g: &mut TenantInner, index: usize, what: &str, crash: &Crash) {
        self.close_menus_of(g, index);
        let Some(one) = g.plugins.as_mut().and_then(|c| c.installed.get_mut(index)) else { return };
        let name = one.plugin.config.name.clone();
        tracing::error!(instance = self.whereabouts(), "[{name}] crashed during {what}: {}", crash.0);
        one.crashes.retain(|t| t.elapsed() < Duration::from_secs(60));
        one.crashes.push(Instant::now());
        let again = one.crashes.len() < CRASHES;
        if !again {
            one.off = true;
            tracing::error!(instance = self.whereabouts(), "[{name}] is off now, because it crashed {CRASHES} times within a minute. `plugins reload {name}` starts it again");
        } else if let Err(e) = self.start_copy(g, index) {
            tracing::error!(instance = self.whereabouts(), "[{name}] is off now: {e}");
        }
        if let Some(c) = &mut g.plugins {
            c.waits.retain(|w| w.1 != index);
            c.jobs.retain(|_, p| *p != index);
            c.listen();
        }
    }

    /// A new copy with its setup done. The plugin is off if that fails.
    fn start_copy(&self, g: &mut TenantInner, index: usize) -> Result<(), String> {
        let home = self.home.as_ref().ok_or("no Network")?;
        let plugin = g.plugins.as_ref().and_then(|c| c.installed.get(index)).map(|p| p.plugin.clone()).ok_or("gone")?;
        let started = plugin.module.start().and_then(|mut copy| {
            let message = setup_message(&plugin, &home.place(), false);
            let mut desk = InWorld { rt: self, g: &mut *g, plugin: index };
            let answer = copy.call(&mut desk, &message, SETUP_LIMIT).map_err(|c| c.0)?.map_err(|e| e.message)?;
            let registration: Registration = serde_json::from_value(answer).map_err(|e| e.to_string())?;
            Ok((copy, registration))
        });
        let c = g.plugins.as_mut().ok_or("gone")?;
        let clock = c.clock;
        let one = &mut c.installed[index];
        match started {
            Ok((copy, registration)) => {
                one.timers = registration.timers.iter().map(|t| (t.id, t.ticks.max(1), clock + u64::from(t.ticks.max(1)))).collect();
                one.copy = Some(Box::new(copy));
                one.registration = registration;
                one.off = false;
                Ok(())
            }
            Err(e) => {
                one.off = true;
                Err(e)
            }
        }
    }

    /// Bring in the plugins of the current set. Those that were in the last one already go on as if nothing happened,
    /// with their memory, timers and menus.
    pub(crate) fn load_plugins(&self, g: &mut TenantInner) {
        let Some(home) = &self.home else { return };
        let set = home.layout.plugins.set();
        let place = home.place();
        let here: Vec<Arc<Plugin>> = set.plugins.iter().filter(|p| p.config.reaches(&place)).cloned().collect();
        // Where each of those that run is from now on.
        let running = g.plugins.iter().flat_map(|c| &c.installed);
        let moves: Vec<Option<usize>> = running.map(|p| here.iter().position(|n| Arc::ptr_eq(n, &p.plugin))).collect();
        self.stop_plugins(g, |index| moves[index].is_none());
        self.settle_later(g);
        let mut c = g.plugins.take().unwrap_or_else(|| Box::new(Copies::new(home.layout.network)));
        c.set = set;
        c.commands = crate::commands::builtin::commands(home.layout.network);
        let mut kept: Vec<Option<Installed>> = here.iter().map(|_| None).collect();
        for (one, to) in std::mem::take(&mut c.installed).into_iter().zip(&moves) {
            if let Some(to) = to {
                kept[*to] = Some(one);
            }
        }
        let fresh: Vec<bool> = kept.iter().map(Option::is_none).collect();
        let new = |plugin| Installed {
            plugin,
            registration: Registration::default(),
            copy: None,
            timers: Vec::new(),
            crashes: Vec::new(),
            off: true,
            warned: None,
        };
        c.installed = here.into_iter().zip(kept).map(|(plugin, old)| old.unwrap_or_else(|| new(plugin))).collect();
        c.follow(&moves);
        g.plugins = Some(c);
        for (index, fresh) in fresh.into_iter().enumerate() {
            let mut problem = if fresh { self.start_copy(g, index).err() } else { None };
            let Some(c) = &mut g.plugins else { return };
            if problem.is_none() {
                let before = c.commands.len();
                problem = check(index, &c.installed[index].registration, &mut c.commands).err();
                if problem.is_some() {
                    c.commands.truncate(before);
                    c.installed[index].off = true;
                }
            }
            if let Some(problem) = problem {
                tracing::error!(instance = self.whereabouts(), "[{}] is off: {problem}", c.installed[index].plugin.config.name);
            }
        }
        if let Some(c) = &mut g.plugins {
            c.listen();
            c.epoch = 0;
        }
    }

    /// Fix who hears what is still to be told. A plugin that comes now does not hear what was before it.
    fn settle_later(&self, g: &mut TenantInner) {
        let Some(c) = &mut g.plugins else { return };
        let mut later = Vec::new();
        for one in std::mem::take(&mut c.later) {
            match one {
                Later::Everybody(event) => {
                    let call = |event| Call::Event { phase: Phase::After, event };
                    let listeners = c.listeners(event.kind(), Phase::After);
                    later.extend(listeners.into_iter().map(|index| Later::One(index, call(event.clone()))));
                }
                one => later.push(one),
            }
        }
        c.later = later;
    }

    /// Tell copies that it is over, and take away what they show.
    fn stop_plugins(&self, g: &mut TenantInner, which: impl Fn(usize) -> bool) {
        let count = g.plugins.as_ref().map_or(0, |c| c.installed.len());
        let mut names = Vec::new();
        for index in (0..count).filter(|index| which(*index)) {
            self.close_menus_of(g, index);
            self.call(g, index, &Call::Stop, GAME_LIMIT);
            names.extend(g.plugins.as_ref().map(|c| c.installed[index].plugin.config.name.clone()));
        }
        let theirs = |p: &crate::tenant::ConnectedPlayer| p.sidebar.as_ref().is_some_and(|s| names.contains(&s.plugin));
        let ids: Vec<i32> = g.players.iter().filter(|(_, p)| theirs(p)).map(|(eid, _)| *eid).collect();
        ids.into_iter().for_each(|eid| self.show_sidebar(g, eid, None));
    }

    /// Plugins start with the first player, not with the Instance.
    pub(crate) fn ensure_plugins(&self, g: &mut TenantInner) {
        if g.plugins.is_none() {
            self.load_plugins(g);
        }
    }

    /// The Instance falls asleep. If somebody comes after all, the plugins start anew.
    pub(crate) fn retire_plugins(&self, g: &mut TenantInner) {
        self.stop_plugins(g, |_| true);
        g.plugins = None;
    }

    /// Before everything else in a tick: news for the plugins, and what became of ranks since the last one.
    pub(crate) fn tick_plugins(&self, g: &mut TenantInner) {
        let Some(home) = &self.home else { return };
        if g.plugins.is_none() && (!g.players.is_empty() || !home.room.letters.lock().is_empty()) {
            self.load_plugins(g);
        }
        let Some(c) = &mut g.plugins else { return };
        if c.set.number != home.layout.plugins.number() {
            self.load_plugins(g);
            let ids: Vec<i32> = g.players.keys().copied().collect();
            ids.into_iter().for_each(|eid| self.send_commands(g, eid));
        }
        let Some(c) = &mut g.plugins else { return };
        c.clock += 1;
        let clock = c.clock;
        let epoch = home.layout.permissions.epoch();
        if std::mem::replace(&mut c.epoch, epoch) != epoch {
            self.refresh_permissions(g);
        }
        let Some(c) = &mut g.plugins else { return };
        for later in std::mem::take(&mut c.later) {
            match later {
                Later::One(index, call) => self.tell_plugin(g, index, &call),
                Later::Everybody(event) => {
                    let kind = event.kind();
                    let call = Call::Event { phase: Phase::After, event };
                    for index in self.listeners(g, kind, Phase::After) {
                        self.tell_plugin(g, index, &call);
                    }
                }
            }
        }
        let letters = std::mem::take(&mut *home.room.letters.lock());
        letters.into_iter().for_each(|letter| self.deliver(g, letter));
        let Some(c) = &mut g.plugins else { return };
        if c.installed.is_empty() {
            return;
        }
        let mut due = Vec::new();
        c.waits.retain(|w| {
            let now = w.0 <= clock;
            if now {
                due.push((w.1, Call::Complete { op: w.2, result: Ok(Value::Null) }));
            }
            !now
        });
        for (index, one) in c.installed.iter_mut().enumerate().filter(|p| !p.1.off) {
            for (id, every, next) in one.timers.iter_mut().filter(|t| t.2 <= clock) {
                *next = clock + u64::from(*every);
                due.push((index, Call::Timer { id: *id }));
            }
        }
        for (index, call) in due {
            self.tell_plugin(g, index, &call);
        }
    }

    /// Give a plugin a message whose answer does not matter. An error goes to the log.
    pub(crate) fn tell_plugin(&self, g: &mut TenantInner, index: usize, call: &Call) {
        if let Some(Err(e)) = self.call(g, index, call, GAME_LIMIT) {
            self.log_error(g, index, call, &e);
        }
    }

    fn log_error(&self, g: &TenantInner, index: usize, call: &Call, e: &Error) {
        let name = g.plugins.as_ref().and_then(|c| c.installed.get(index)).map_or("?", |p| p.plugin.config.name.as_str());
        tracing::error!(instance = self.whereabouts(), "[{name}] {}: {e}", describe(call));
    }

    fn deliver(&self, g: &mut TenantInner, letter: Letter) {
        let find = |g: &TenantInner, name: &str| {
            g.plugins.as_ref().and_then(|c| c.installed.iter().position(|p| p.plugin.config.name == name))
        };
        match letter {
            Letter::Complete { plugin, number, op, result } => {
                let Some(c) = &mut g.plugins else { return };
                c.jobs.remove(&op);
                if let Some(index) = c.installed.iter().position(|p| p.plugin.config.name == plugin && p.plugin.number == number) {
                    self.tell_plugin(g, index, &Call::Complete { op, result });
                }
            }
            Letter::Message { plugin, topic, from, payload, answer } => {
                let result = match find(g, &plugin) {
                    Some(index) => self.call(g, index, &Call::Message { topic, from, payload }, GAME_LIMIT),
                    None => None,
                };
                if let Some(answer) = answer {
                    answer.send(result.unwrap_or_else(|| Err(gone("The plugin does not run there"))));
                }
            }
        }
    }

    fn listeners(&self, g: &TenantInner, kind: EventKind, phase: Phase) -> Vec<usize> {
        g.plugins.as_ref().map_or_else(Vec::new, |c| c.listeners(kind, phase))
    }

    /// Ask every plugin whether something may happen, in the order they are configured. `None` means no; otherwise it
    /// is the event as they left it.
    pub(crate) fn may_happen(&self, g: &mut TenantInner, event: Event) -> Option<Event> {
        let fragile = matches!(event.kind(), EventKind::PlayerDamage | EventKind::Explosion);
        let before = g.plugins.as_mut().map(|c| {
            let now = fragile || c.deciding;
            std::mem::replace(&mut c.deciding, now)
        });
        let result = self.ask_all(g, event);
        if let (Some(c), Some(before)) = (&mut g.plugins, before) {
            c.deciding = before;
        }
        result
    }

    fn ask_all(&self, g: &mut TenantInner, event: Event) -> Option<Event> {
        let kind = event.kind();
        let mut event = event;
        for index in self.listeners(g, kind, Phase::Before) {
            let call = Call::Event { phase: Phase::Before, event };
            let answer = self.call(g, index, &call, GAME_LIMIT);
            let Call::Event { event: same, .. } = call else { unreachable!() };
            event = same;
            let reply = match answer {
                None => continue,
                Some(Ok(answer)) => serde_json::from_value::<EventReply>(answer).map_err(Error::from),
                Some(Err(e)) => Err(e),
            };
            let reply = reply.unwrap_or_else(|e| {
                // A plugin that protects something and fails must not let everything through.
                self.log_error(g, index, &Call::Event { phase: Phase::Before, event: event.clone() }, &e);
                let message = atomic_plugin_api::Text::new("Something went wrong, so this was not done").red();
                EventReply { deny: true, message: Some(message), event: None }
            });
            if reply.deny {
                if let (Some(message), Some(player)) = (&reply.message, event.player()) {
                    if let Some(p) = g.players.values().find(|p| p.uuid == player.0) {
                        let _ = p.tx.try_send(encode_system_chat_text(&super::values::text(message), true, self.compression));
                    }
                }
                return None;
            }
            if let Some(changed) = reply.event.filter(|e| e.kind() == kind) {
                event = changed;
            }
        }
        Some(event)
    }

    /// Tell every plugin that something happened, at the beginning of the next tick. What they do then cannot get in the
    /// way of what is still going on.
    pub(crate) fn happened(&self, g: &mut TenantInner, event: Event) {
        if let Some(c) = &mut g.plugins {
            c.later.push(Later::Everybody(event));
        }
    }

    pub(super) fn tell_later(&self, g: &mut TenantInner, index: usize, call: Call) {
        if let Some(c) = &mut g.plugins {
            c.later.push(Later::One(index, call));
        }
    }

    /// Run a command of a plugin. Errors go to the player.
    pub(crate) fn plugin_command(&self, g: &mut TenantInner, eid: i32, index: usize, handler: u32, args: Vec<Option<ArgValue>>) {
        let Some(player) = g.players.get(&eid).map(super::values::player) else { return };
        let call = Call::Command { handler, player, args };
        let answer = self.call(g, index, &call, GAME_LIMIT);
        g.outcome = (matches!(answer, Some(Ok(_))), 1);
        match answer {
            None => self.cmd_failure(g, eid, Text::lit("This plugin is switched off")),
            Some(Ok(_)) => {}
            Some(Err(e)) => {
                if matches!(e.code, ErrorCode::Unsupported | ErrorCode::Invalid) || e.message.ends_with("crashed") {
                    self.log_error(g, index, &call, &e);
                }
                self.cmd_failure(g, eid, Text::lit(e.message));
            }
        }
    }

    /// What a plugin proposes for one of its arguments.
    pub(crate) fn plugin_suggestions(
        &self, g: &mut TenantInner, eid: i32, index: usize, provider: u32, input: &str, previous: Vec<Option<ArgValue>>,
    ) -> Vec<Suggestion> {
        let Some(player) = g.players.get(&eid).map(super::values::player) else { return Vec::new() };
        let call = Call::Suggest { provider, player, input: input.into(), previous };
        let list = match self.call(g, index, &call, GAME_LIMIT) {
            Some(Ok(list)) => serde_json::from_value(list).unwrap_or_default(),
            Some(Err(e)) => {
                self.log_error(g, index, &call, &e);
                Vec::new()
            }
            None => Vec::new(),
        };
        crate::commands::typed::fitting(list, input)
    }

    /// One plugin calls what another one exports.
    pub(super) fn call_export(&self, g: &mut TenantInner, from: usize, plugin: &str, name: &str, input: Value) -> Result<Value, Error> {
        let instance = self.home.as_ref().map_or_else(String::new, |h| h.place().address());
        let installed = &g.plugins.as_ref().ok_or_else(|| gone("No plugins"))?.installed;
        let caller = &installed[from].plugin.config;
        let caller = Caller { plugin: caller.name.clone(), scope: caller.scope, instance };
        let index = exporter(installed.iter().map(|p| (&*p.plugin, &p.registration)), plugin, name)?;
        let call = Call::Export { name: name.into(), caller, input };
        match self.call(g, index, &call, GAME_LIMIT) {
            Some(answer) => answer,
            None => Err(Error::new(ErrorCode::Unavailable, format!("The plugin {plugin} is off, or waits for this call itself"))),
        }
    }

    pub(crate) fn plugin_player(g: &TenantInner, eid: i32) -> Option<Player> {
        g.players.get(&eid).map(super::values::player)
    }

    /// Lines about the plugins here, for `/plugins`.
    pub(crate) fn describe_plugins(&self, g: &TenantInner) -> Vec<String> {
        let Some(c) = g.plugins.as_ref().filter(|c| !c.installed.is_empty()) else {
            return vec!["No plugins reach this Instance".into()];
        };
        let line = |p: &Installed| {
            let state = match (&p.copy, p.off) {
                (_, true) => "off, see the log".into(),
                (Some(copy), _) => format!("{} KiB", copy.memory() >> 10),
                _ => "busy".into(),
            };
            let scope = format!("{:?}", p.plugin.config.scope);
            format!("{} {} ({scope}, {state})", p.plugin.config.name, p.registration.version)
        };
        c.installed.iter().map(line).collect()
    }
}

/// The plugin that has this name and exports this.
pub(super) fn exporter<'a>(
    mut all: impl Iterator<Item = (&'a Plugin, &'a Registration)>, plugin: &str, name: &str,
) -> Result<usize, Error> {
    let mut there = false;
    let found = all.position(|(p, r)| {
        let named = p.config.name == plugin;
        there |= named;
        named && r.exports.iter().any(|e| e == name)
    });
    found.ok_or_else(|| {
        gone(&if there { format!("The plugin {plugin} exports no {name}") } else { format!("No plugin {plugin} reaches this Instance") })
    })
}

impl Layout {
    /// Load the plugins of the configuration for the first time, and make sure that all of them work.
    pub fn start_plugins(&self, configs: Vec<PluginConfig>) -> Result<(), String> {
        self.plugins.know(&configs);
        let set = self.plugins.prepare(configs)?;
        self.permissions.declare(self.check_plugins(&set, &self.map())?);
        self.plugins.put(set);
        Ok(())
    }

    /// The plugins in the configuration as it is now, and the Instances they are for.
    fn configured_plugins(&self) -> Result<(Vec<PluginConfig>, super::Map), String> {
        let found = self.source.as_ref().ok_or("There is no configuration to load plugins from")?()?;
        let map = self.map();
        if found.network != self.network || super::Map::of(Arc::new(found.structure)).places != map.places {
            return Err("There are other Services or Instances in the files now. Use `network reload`, which loads the plugins as well".into());
        }
        self.plugins.know(&found.plugins);
        Ok((found.plugins, map))
    }

    /// Load everything anew. If anything is wrong, the plugins that run stay.
    pub fn reload_plugins(&self) -> Result<String, String> {
        let _one = self.plugins.loading.lock();
        let (configs, map) = self.configured_plugins()?;
        let set = self.plugins.prepare(configs)?;
        self.permissions.declare(self.check_plugins(&set, &map)?);
        let names: Vec<&str> = set.plugins.iter().map(|p| p.config.name.as_str()).collect();
        let said = if names.is_empty() { "No plugins are configured".into() } else { format!("Loaded {}", names.join(", ")) };
        self.plugins.put(set);
        tracing::info!("{said}");
        Ok(said)
    }

    /// Load, unload or reload the plugin of this name wherever it is installed. All others go on. If anything is wrong,
    /// nothing changes.
    pub fn change_plugin(&self, name: &str, change: Change) -> Result<String, String> {
        let _one = self.plugins.loading.lock();
        let running = self.plugins.set();
        let runs = running.plugins.iter().any(|p| p.config.name == name);
        if !runs && change != Change::Load {
            return Err(match &self.plugins.names(true)[..] {
                [] => format!("{name} is not loaded, and no other plugin is"),
                all => format!("{name} is not loaded. These are: {}", all.join(", ")),
            });
        }
        let (plugins, map, said) = if change == Change::Unload {
            let rest = running.plugins.iter().filter(|p| p.config.name != name).cloned().collect();
            let said = format!("Unloaded {name}. `plugins load {name}` brings it back, and so does a reload of everything or a restart");
            (rest, self.map(), said)
        } else {
            let (configs, map) = self.configured_plugins()?;
            let mut wanted: Vec<PluginConfig> = configs.iter().filter(|c| c.name == name).cloned().collect();
            if wanted.is_empty() {
                return Err(if runs {
                    format!("{name} is in no list of plugins in the configuration any more. `plugins unload {name}` stops it")
                } else {
                    format!("{name} is in no list of plugins in the configuration. Add it to `plugins = [...]` of the place where it should run")
                });
            }
            let mut plugins = running.plugins.clone();
            if change == Change::Load {
                wanted.retain(|c| !running.plugins.iter().any(|p| p.config.same_place(c)));
                if wanted.is_empty() {
                    return Err(format!("{name} is loaded already. `plugins reload {name}` loads it anew"));
                }
            } else {
                plugins.retain(|p| p.config.name != name);
            }
            for plugin in self.plugins.prepare(wanted)?.plugins {
                // Plugins are asked in the order of the configuration.
                let before = configs.iter().take_while(|c| !c.same_place(&plugin.config));
                let before: Vec<&PluginConfig> = before.collect();
                let last = plugins.iter().rposition(|p| before.iter().any(|c| c.same_place(&p.config)));
                plugins.insert(last.map_or(0, |i| i + 1), plugin);
            }
            (plugins, map, format!("{} {name}", if change == Change::Load { "Loaded" } else { "Reloaded" }))
        };
        let set = Set { number: running.number + 1, plugins };
        self.permissions.declare(self.check_plugins(&set, &map)?);
        self.plugins.put(set);
        tracing::info!("{said}");
        Ok(said)
    }
}

/// What to do with a single plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Load,
    Unload,
    Reload,
}
