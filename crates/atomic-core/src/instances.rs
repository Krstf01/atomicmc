//! Instances that plugins make while the server runs, out of a folder in `templates/`.
//!
//! They look like those of the configuration and are read like them, but live in folders of their own: `runtime/` for
//! those that end with the server, `state/managed/` for the others. All work with files happens on a thread beside the
//! game. Only the moment in which an Instance appears or is gone is one for everybody.

use crate::hypervisor::Hypervisor;
use crate::layout::{Instance, Layout, Structure, places};
use crate::permissions::{At, in_order};
use crate::scene::config::{HOLOGRAMS, NPCS};
use crate::tenant::TenantRuntime;
use crate::worlds::config::FILE as WORLD;
use crate::worlds::load::MAPS;
use crate::worlds::make::{link, rename};
use crate::worlds::save::{BLOCKS, STATE};
use atomic_plugin_api::{Error, ErrorCode, InstanceInfo, NewInstance};
use atomic_storage::AtomicStore;
use atomic_world::World;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Weak};

pub const TEMPLATES: &str = "templates";
/// Instances that end with the server.
pub const RUNTIME: &str = "runtime";
/// Instances that plugins made to stay.
pub const MANAGED: &str = "state/managed";
/// The configuration of an Instance.
pub const CONFIG: &str = "instance.toml";
/// What it is called once the Instance was taken away, so that nobody reads it again.
pub const RETIRED: &str = "instance.toml.retired";
/// Instances under way at the same time.
const AT_ONCE: usize = 64;

/// How an Instance came to be that is not from the configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub template: String,
    /// Whether it is still there after the server restarted.
    pub persistent: bool,
}

/// Reads the configuration of an Instance in a folder. With an id and a Template, it is written there first, out of the
/// file of the Template.
pub type OpenInstance = Box<dyn Fn(&Path, Option<(&str, &str)>, bool) -> Result<Instance, String> + Send + Sync>;

type Outcome<T> = Result<T, Error>;
/// Takes the result of something that was done beside the game.
pub(crate) type Then<T> = Box<dyn FnOnce(Outcome<T>) + Send>;

fn error<T>(code: ErrorCode, message: impl Into<String>) -> Outcome<T> {
    Err(Error::new(code, message))
}

fn failed(why: impl std::fmt::Display) -> Error {
    Error::failed(why.to_string())
}

/// A name nobody else can take meanwhile.
pub(crate) struct Taken {
    layout: Arc<Layout>,
    service: String,
    name: String,
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.layout.making.lock().remove(&(self.service.clone(), self.name.clone()));
    }
}

/// Threads at work on Instances.
static ASIDE: AtomicUsize = AtomicUsize::new(0);

/// Do something beside the game.
fn aside(work: impl FnOnce() + Send + 'static) {
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            ASIDE.fetch_sub(1, Ordering::Release);
        }
    }
    ASIDE.fetch_add(1, Ordering::Acquire);
    let done = Done;
    let run = move || {
        let _done = done;
        work();
    };
    if let Err(e) = std::thread::Builder::new().name("atomic-instance".into()).spawn(run) {
        tracing::error!("Could not start a thread to work on an Instance: {e}");
    }
}

/// Do something beside the game that a plugin asked for, unless it asks for too much.
fn begin<T: 'static>(then: Then<T>, work: impl FnOnce(Then<T>) + Send + 'static) {
    if ASIDE.load(Ordering::Acquire) >= AT_ONCE {
        return then(error(ErrorCode::Busy, format!("{AT_ONCE} Instances are under way already")));
    }
    aside(move || work(then));
}

/// Everything a new Instance has from its Template. Terrain is the same file, which nobody ever changes.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let said = |e: std::io::Error, path: &Path| format!("{}: {e}", path.display());
    std::fs::create_dir_all(to.join("worlds")).map_err(|e| said(e, to))?;
    let worlds = from.join("worlds");
    for entry in std::fs::read_dir(&worlds).into_iter().flatten().flatten() {
        let (folder, name) = (entry.path(), entry.file_name());
        if !name.to_str().is_some_and(World::valid_name) || !folder.join(WORLD).is_file() {
            continue;
        }
        let to = to.join("worlds").join(&name);
        std::fs::create_dir_all(&to).map_err(|e| said(e, &to))?;
        for file in [WORLD, STATE, BLOCKS, NPCS, HOLOGRAMS] {
            match std::fs::copy(folder.join(file), to.join(file)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(said(e, &folder.join(file))),
                _ => {}
            }
        }
        for map in MAPS.iter().filter(|m| folder.join(m).exists()) {
            link(&folder.join(map), &to.join(map))?;
        }
    }
    Ok(())
}

/// Windows refuses while a virus scanner looks at something in it.
fn remove(folder: &Path) {
    for last in [false, false, false, true] {
        match std::fs::remove_dir_all(folder) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) if last => tracing::error!("{} is still there: {e}", folder.display()),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
}

fn folder_of(root: &Path, persistent: bool, service: &str, name: &str) -> PathBuf {
    root.join(if persistent { MANAGED } else { RUNTIME }).join(service).join(name)
}

/// The folders of Instances below `runtime/` or `state/managed/`, with their Service and name.
pub fn folders(root: &Path, persistent: bool) -> Vec<(String, String, PathBuf)> {
    let list = |folder: &Path| -> Vec<(String, PathBuf)> {
        let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let named = all.filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())));
        let mut named: Vec<_> = named.filter(|(name, path)| !name.starts_with('.') && path.is_dir()).collect();
        named.sort();
        named
    };
    let services = list(&root.join(if persistent { MANAGED } else { RUNTIME }));
    services
        .into_iter()
        .flat_map(|(service, path)| list(&path).into_iter().map(move |(name, path)| (service.clone(), name, path)))
        .collect()
}

/// Put a persistent Instance away that nobody can go to any more.
fn put_away(root: &Path, service: &str, name: &str, folder: &Path) -> Result<PathBuf, String> {
    let removed = root.join("state/removed/instances");
    std::fs::create_dir_all(&removed).map_err(failed_to(&removed))?;
    let first = format!("{service}.{name}-{}", crate::panel::now_epoch());
    let free =
        (0..).map(|n| removed.join(if n == 0 { first.clone() } else { format!("{first}-{n}") })).find(|p| !p.exists());
    let to = free.expect("unbounded candidates");
    rename(folder, &to)?;
    Ok(to)
}

fn failed_to(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

/// Before the server starts: Instances that ended with the last run go, and what was not finished then is finished.
/// Gives back the ids of those that are gone.
pub fn tidy(root: &Path) -> Vec<String> {
    let mut gone = Vec::new();
    for service in
        [RUNTIME, MANAGED].iter().flat_map(|f| std::fs::read_dir(root.join(f)).into_iter().flatten().flatten())
    {
        let all = std::fs::read_dir(service.path()).into_iter().flatten().flatten();
        all.filter(|e| e.file_name().to_string_lossy().starts_with(".new-")).for_each(|e| remove(&e.path()));
    }
    for (_, _, folder) in folders(root, false) {
        // Only what the server made itself.
        let text =
            [CONFIG, RETIRED].iter().find_map(|f| std::fs::read_to_string(folder.join(f)).ok()).unwrap_or_default();
        let table: Option<toml::Table> = text.parse().ok();
        let Some(id) =
            table.filter(|t| t.contains_key("template")).and_then(|t| Some(t.get("storage_id")?.as_str()?.to_string()))
        else {
            continue;
        };
        gone.push(id);
        remove(&folder);
    }
    for (service, name, folder) in folders(root, true) {
        if folder.join(RETIRED).is_file() && !folder.join(CONFIG).is_file() {
            if let Err(why) = put_away(root, &service, &name, &folder) {
                tracing::error!("{service}/{name} was taken away, but its folder is still there. {why}");
            }
        }
    }
    gone
}

impl Layout {
    fn hypervisor(&self) -> Option<Arc<Hypervisor>> {
        self.server.get().and_then(Weak::upgrade)
    }

    /// Whether Instances are being made or taken away.
    pub fn is_making(&self) -> bool {
        ASIDE.load(Ordering::Acquire) > 0 || !self.making.lock().is_empty()
    }

    /// Take another list of Instances over. `loading` is held meanwhile.
    fn change(&self, how: impl FnOnce(&mut Structure)) {
        let mut structure = Structure::clone(&self.now());
        how(&mut structure);
        let all = in_order(places(&structure.services));
        // Nobody wakes an Instance in between that is not there any more.
        let _gate = self.gate.write();
        self.permissions.keep_places(all);
        self.put(Arc::new(structure));
    }

    fn describe(&self, service: &str, name: &str, instance: &Instance) -> InstanceInfo {
        let room = self.plugins.room(&instance.storage_id);
        InstanceInfo {
            service: service.into(),
            instance: name.into(),
            players: room.as_ref().map_or(0, |r| r.players.lock().len() as u32),
            max_players: u32::from(instance.max_players),
            awake: room.is_some(),
            template: instance.made.as_ref().map(|m| m.template.clone()),
        }
    }

    /// Whether an Instance can be made like this, and a name for it.
    pub(crate) fn plan_instance(self: &Arc<Self>, new: &NewInstance) -> Outcome<Taken> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if !self.network || self.open_instance.is_none() {
            return error(
                ErrorCode::Unavailable,
                "A single server cannot have more Instances. Turn it into a Network with `atomic-server upgrade`",
            );
        }
        let now = self.now();
        let Some(service) = now.services.get(&new.service) else {
            return error(ErrorCode::Gone, format!("There is no Service {}", new.service));
        };
        if !World::valid_name(&new.template) || !self.root.join(TEMPLATES).join(&new.template).is_dir() {
            return error(ErrorCode::Gone, format!("There is no Template {:?} in {TEMPLATES}/", new.template));
        }
        if let Some(name) = new.name.as_ref().filter(|n| !World::valid_name(n)) {
            return error(
                ErrorCode::Invalid,
                format!("{name:?} cannot be the name of an Instance. Use up to 32 lower case letters, digits, - and _"),
            );
        }
        let mut making = self.making.lock();
        let is_free = |making: &BTreeSet<(String, String)>, name: &str| {
            let folders =
                [folder_of(&self.root, false, &new.service, name), folder_of(&self.root, true, &new.service, name)];
            let own = self.root.join("services").join(&new.service).join("instances").join(name);
            !service.instances.contains_key(name)
                && !making.contains(&(new.service.clone(), name.into()))
                && !own.exists()
                && !folders.iter().any(|f| f.exists())
        };
        let name = match &new.name {
            Some(name) if is_free(&making, name) => name.clone(),
            Some(name) => {
                return error(ErrorCode::Invalid, format!("There is an Instance {}/{name} already", new.service));
            }
            None => {
                let short: String = new.template.chars().take(20).collect();
                let numbered = std::iter::repeat_with(|| format!("{short}-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
                numbered.into_iter().find(|name| is_free(&making, name)).expect("unbounded candidates")
            }
        };
        making.insert((new.service.clone(), name.clone()));
        Ok(Taken { layout: self.clone(), service: new.service.clone(), name })
    }

    /// Make an Instance. Takes a moment, so not in the middle of the game.
    pub(crate) fn make_instance(&self, new: &NewInstance, taken: &Taken) -> Outcome<InstanceInfo> {
        let begun = std::time::Instant::now();
        let (service, name) = (&taken.service, &taken.name);
        let open = self.open_instance.as_ref().ok_or_else(|| failed("no Network"))?;
        let folder = folder_of(&self.root, new.persistent, service, name);
        let temp = folder.with_file_name(format!(".new-{name}"));
        // Never the id of one that had this name before: nothing of it may come back.
        let id = format!("{service}.{name}.{:012x}", rand::random::<u64>() >> 16);
        let private = self.now().services.get(service).is_some_and(|s| s.private);
        let prepare = || -> Result<(), String> {
            remove(&temp);
            copy(&self.root.join(TEMPLATES).join(&new.template), &temp)?;
            open(&temp, Some((&id, &new.template)), private).map(drop)
        };
        // `network reload` does not see the folder before it is part of the Network.
        let appear = || -> Result<Arc<Instance>, String> {
            let _one = self.plugins.loading.lock();
            if !self.now().services.contains_key(service) {
                return Err(format!("There is no Service {service} any more"));
            }
            rename(&temp, &folder)?;
            let made = Some(Made { template: new.template.clone(), persistent: new.persistent });
            let instance = Arc::new(Instance { made, ..open(&folder, None, private)? });
            self.change(|s| {
                s.services.get_mut(service).map(|s| s.instances.insert(name.clone(), instance.clone()));
            });
            Ok(instance)
        };
        let instance = prepare().and_then(|()| appear()).map_err(|why| {
            remove(&temp);
            remove(&folder);
            failed(why)
        })?;
        tracing::info!(
            "New Instance {service}/{name} from the Template {} in {} ms",
            new.template,
            begun.elapsed().as_millis()
        );
        Ok(self.describe(service, name, &instance))
    }

    /// Whether this is an Instance that plugins may take away, and its name for as long as that lasts.
    pub(crate) fn plan_retirement(self: &Arc<Self>, address: &str) -> Outcome<(Taken, NewInstance)> {
        let now = self.now();
        let found = address
            .split_once('/')
            .and_then(|(service, name)| Some((service, name, now.services.get(service)?.instances.get(name)?)));
        let Some((service, name, instance)) = found else {
            return error(ErrorCode::Gone, format!("There is no Instance {address}"));
        };
        let Some(made) = &instance.made else {
            return error(
                ErrorCode::Forbidden,
                format!("{address} is in the configuration of the server, so plugins cannot take it away"),
            );
        };
        if !self.making.lock().insert((service.into(), name.into())) {
            return error(ErrorCode::Busy, format!("{address} is on its way already"));
        }
        let taken = Taken { layout: self.clone(), service: service.into(), name: name.into() };
        Ok((
            taken,
            NewInstance {
                service: service.into(),
                template: made.template.clone(),
                name: Some(name.into()),
                persistent: made.persistent,
            },
        ))
    }

    /// Take an Instance out of the Network, send its players away, and do away with its files once it sleeps.
    pub(crate) fn retire_instance(
        self: &Arc<Self>,
        taken: Taken,
        then: impl FnOnce(Taken, Outcome<()>) + Send + 'static,
    ) {
        let (service, name) = (taken.service.clone(), taken.name.clone());
        let one = self.plugins.loading.lock();
        let Some(instance) = self.now().services.get(&service).and_then(|s| s.instances.get(&name)).cloned() else {
            drop(one);
            return then(taken, error(ErrorCode::Gone, format!("There is no Instance {service}/{name} any more")));
        };
        let folder = instance.config.parent().map(Path::to_path_buf).unwrap_or_default();
        // A restart in the middle of this must not bring it back.
        if let Err(why) = rename(&instance.config, &folder.join(RETIRED)) {
            drop(one);
            return then(taken, Err(failed(why)));
        }
        self.change(|s| {
            s.services.get_mut(&service).map(|s| s.instances.remove(&name));
        });
        self.plugins.forget_place(&At::Instance(instance.storage_id.clone()));
        drop(one);
        let persistent = instance.made.as_ref().is_some_and(|m| m.persistent);
        let (layout, id) = (self.clone(), instance.storage_id.clone());
        let clean = move || {
            if let Some(server) = layout.hypervisor() {
                server.saver.settle(AtomicStore::tenant_hash(&id));
                if !persistent {
                    let _ = server.store.delete_tenant(AtomicStore::tenant_hash(&id));
                }
            }
            layout.plugins.forget_room(&id);
            let done = if persistent {
                put_away(&layout.root, &taken.service, &taken.name, &folder).map(|to| {
                    tracing::info!("{} is gone. If somebody misses it, its folder is {}", taken.address(), to.display())
                })
            } else {
                remove(&folder);
                tracing::info!("{} is gone", taken.address());
                Ok(())
            };
            then(taken, done.map_err(failed));
        };
        let awake = self.hypervisor().and_then(|s| {
            s.active_tenants
                .get(&AtomicStore::tenant_hash(&instance.storage_id))
                .map(|t| (s.clone(), t.value().clone()))
        });
        match awake {
            Some((server, tenant)) => tenant.retire(&server, Box::new(move || aside(clean)), !persistent),
            None => clean(),
        }
    }

    /// Make one beside the game, and tell how it went.
    pub(crate) fn make_instance_aside(self: &Arc<Self>, new: NewInstance, then: Then<InstanceInfo>) {
        let layout = self.clone();
        begin(then, move |then| {
            then(layout.plan_instance(&new).and_then(|taken| layout.make_instance(&new, &taken)));
        });
    }

    pub(crate) fn retire_instance_aside(self: &Arc<Self>, address: String, then: Then<()>) {
        let layout = self.clone();
        begin(then, move |then| match layout.plan_retirement(&address) {
            Ok((taken, _)) => layout.retire_instance(taken, |taken, result| {
                drop(taken);
                then(result);
            }),
            Err(why) => then(Err(why)),
        });
    }

    /// Take one away and make it again, with the same address.
    pub(crate) fn reset_instance_aside(self: &Arc<Self>, address: String, then: Then<InstanceInfo>) {
        let layout = self.clone();
        begin(then, move |then| match layout.plan_retirement(&address) {
            Ok((taken, new)) => {
                let again = layout.clone();
                layout.retire_instance(taken, move |taken, gone| {
                    let result = gone.and_then(|()| again.make_instance(&new, &taken));
                    drop(taken);
                    then(result);
                });
            }
            Err(why) => then(Err(why)),
        });
    }
}

/// Wait for something that is done beside the game.
pub(crate) fn wait<T: Send + 'static>(start: impl FnOnce(Then<T>), at_most: std::time::Duration) -> Outcome<T> {
    let (tx, rx) = mpsc::channel();
    start(Box::new(move |result| drop(tx.send(result))));
    rx.recv_timeout(at_most).unwrap_or_else(|_| {
        error(ErrorCode::Unavailable, "This takes longer than there is time. It goes on without this copy")
    })
}

impl Taken {
    fn address(&self) -> String {
        format!("{}/{}", self.service, self.name)
    }
}

impl TenantRuntime {
    /// Its Instance is gone. Once everybody has left and it sleeps, `then` is called. With `discard`, nothing of it is saved
    /// any more.
    fn retire(&self, server: &Hypervisor, then: Box<dyn FnOnce() + Send>, discard: bool) {
        let Some(home) = &self.home else { return then() };
        *home.after.lock() = Some(then);
        home.discard.store(discard, Ordering::Relaxed);
        self.close(None);
        // It may have fallen asleep in this moment, without knowing of `then`.
        if !server.active_tenants.contains_key(&self.tenant_hash) {
            self.asleep();
        }
    }

    /// The Instance is not in memory any more.
    pub(crate) fn asleep(&self) {
        if let Some(then) = self.home.as_ref().and_then(|home| home.after.lock().take()) {
            then();
        }
    }

    /// Whether nothing of it has to be saved.
    pub(crate) fn is_discarded(&self) -> bool {
        self.home.as_ref().is_some_and(|home| home.discard.load(Ordering::Relaxed))
    }

    /// Whether it ends with the server.
    pub(crate) fn ends_with_the_server(&self) -> bool {
        self.home.as_ref().is_some_and(|home| home.instance().made.as_ref().is_some_and(|m| !m.persistent))
    }
}
