//! Large edits for plugins, away from the game.
//!
//! A tick only does three things: it notes how the blocks are (which costs next to nothing, because sections are
//! shared), puts finished sections in place, and hands out what changed. Everything else happens in [`pool`]: working
//! out the new sections ([`atomic_edit`]), their light, and files. Small edits are not worth the way there and back,
//! so they are done at once.
//!
//! Edits of one session come one after the other; sessions do not wait for each other.

mod files;
mod light;
mod place;

use crate::plugins::{Return, values};
use crate::tenant::{TenantInner, TenantRuntime};
use crate::vanilla::entity_nbt::be_nbt;
use crate::vanilla::nbt::{Tag, to_snbt};
use atomic_edit::{Bounds, Clipboard, Frozen, Input, Parser, Shape, Turn, area, png};
use atomic_plugin_api::{Action, Edit, EditSession, Edited, Error, ErrorCode, Region};
use atomic_protocol::types::BlockPos;
use atomic_world::{ChunkPos, Dimension};
use place::{Placing, Step};
use rustc_hash::FxHashMap;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// How long a tick may put sections in place, all sessions together.
const TIME: Duration = Duration::from_millis(12);
/// How long the tick an edit begins in may wait for it, so that most are in place at once.
const GRACE: Duration = Duration::from_millis(8);
/// Edits that look at fewer blocks are worked out within the tick.
const AT_ONCE: u64 = 40_000;
/// The answer when the server made a mistake.
const BROKEN: &str = "Something went wrong within the server";
/// How many edits of a session can be undone.
const STEPS: usize = 64;
/// Memory for the edits of all sessions of an Instance that can be undone.
const KEPT: usize = 512 << 20;
/// Requests of one session that may wait.
const WAITING: usize = 256;

/// Threads for edits. They sleep unless there is something to do.
pub(crate) fn pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(2, |n| n.get());
        let name = |i| format!("atomic-edit-{i}");
        // Without a handler, the whole server would end. Whoever waits for the answer sees that none comes.
        let failed = |_| tracing::error!("An edit failed within the server");
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(name).panic_handler(failed).build().expect("edit pool")
    })
}

/// Large things are given back to the system elsewhere.
fn drop_later<T: Send + 'static>(t: T) {
    pool().spawn(move || drop(t));
}

/// The edits of an Instance.
#[derive(Default)]
pub struct Edits {
    sessions: FxHashMap<String, Session>,
    light: FxHashMap<Dimension, light::Light>,
    /// Which session goes first in the next tick.
    turn: usize,
    /// Set by the first edit that begins in a tick: how long all of them may take.
    until: Option<Instant>,
}

#[derive(Default)]
struct Session {
    clipboard: Option<Arc<Clipboard>>,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    /// What [`Action::Find`] found.
    found: Option<Arc<Shape>>,
    queue: VecDeque<Job>,
    now: Option<Now>,
}

impl Session {
    fn idle(&self) -> bool {
        self.queue.is_empty() && self.now.is_none()
    }
}

struct Job {
    edit: Box<Edit>,
    dim: Dimension,
    back: Return,
    began: Instant,
}

/// What a session is at.
enum Now {
    Working(Job, Receiver<Result<Done, String>>),
    /// `left` more steps are undone (or redone) after this one.
    Placing(Job, Box<Placing>, Edited, u32),
}

/// What came out of the pool.
#[derive(Default)]
struct Done {
    step: Option<Step>,
    reply: Edited,
    /// `Some(None)` empties it.
    clipboard: Option<Option<Arc<Clipboard>>>,
    found: Option<Arc<Shape>>,
}

fn invalid(why: impl Into<String>) -> Error {
    Error::new(ErrorCode::Invalid, why.into())
}

fn numbered(id: u16, data: u8) -> u16 {
    crate::worlds::legacy::numbered(id, data)
}

/// Whether both can be read, for a plugin that keeps them for later.
pub(crate) fn check(pattern: Option<&str>, mask: Option<&str>) -> Result<(), Error> {
    atomic_edit::check(pattern, mask, numbered).map_err(invalid)
}

/// Everything a thread needs to work an edit out.
struct Task {
    edit: Box<Edit>,
    region: Option<Arc<Shape>>,
    clipboard: Option<Arc<Clipboard>>,
    world: Option<Frozen>,
    /// Of the server, for files.
    root: PathBuf,
    seed: u64,
}

fn corners(b: Bounds) -> (Option<atomic_plugin_api::BlockPos>, Option<atomic_plugin_api::BlockPos>) {
    let pos = |p: [i32; 3]| Some(atomic_plugin_api::BlockPos::new(p[0], p[1], p[2]));
    (pos(b.from), pos(b.to))
}

impl Task {
    fn run(mut self) -> Result<Done, String> {
        let clip = || self.clipboard.as_deref().ok_or_else(|| "There is nothing in the clipboard".to_string());
        let take = |c: Clipboard| {
            let (from, to) = corners(c.bounds());
            let changed = c.bounds().volume();
            Done { reply: Edited { changed, from, to, ..Default::default() }, clipboard: Some(Some(Arc::new(c))), ..Default::default() }
        };
        match &self.edit.action {
            Action::Rotate { x, y, z } => {
                if [x, y, z].iter().any(|v| *v % 90 != 0) {
                    return Err("The clipboard can be turned by multiples of 90 degrees".into());
                }
                let turn = Turn::quarters(1, y / 90).then(Turn::quarters(0, x / 90)).then(Turn::quarters(2, z / 90));
                return clip().map(|c| take(c.turned(turn)));
            }
            Action::Flip { axis } => {
                let axis = ["x", "y", "z"].iter().position(|a| a == axis).ok_or("There are the axes x, y and z")?;
                return clip().map(|c| take(c.turned(Turn::mirror(axis))));
            }
            Action::ClearClipboard => return Ok(Done { clipboard: Some(None), ..Default::default() }),
            Action::Save { file, overwrite } => {
                files::save(&self.root, file, clip()?, *overwrite)?;
                return Ok(Done { reply: Edited { changed: clip()?.bounds().volume(), ..Default::default() }, ..Default::default() });
            }
            Action::Load { file } => return files::load(&self.root, file).map(take),
            Action::DeleteFile { file } => {
                files::delete(&self.root, file)?;
                return Ok(Done::default());
            }
            Action::Files => return Ok(Done { reply: Edited { names: files::all(&self.root), ..Default::default() }, ..Default::default() }),
            _ => {}
        }
        let mut world = self.world.take().ok_or("There is no world")?;
        if let Some(region) = self.region.as_ref().filter(|_| wants_data(&self.edit.action)) {
            add_generated(&mut world, region);
        }
        let image = |name: &str| {
            let path = crate::worlds::make::below(&self.root, "heightmaps", name)?;
            let bytes = std::fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
            png(&bytes).ok_or_else(|| format!("{name} is no PNG with 8 bits for each colour"))
        };
        let input = Input {
            world,
            action: &self.edit.action,
            mask: self.edit.mask.as_deref(),
            parser: Parser { region: self.region.clone(), clipboard: self.clipboard.clone(), seed: self.seed, numbered: Some(numbered), clock: Arc::default() },
            region: self.region.clone(),
            image: &image,
            seed: self.seed,
        };
        let out = atomic_edit::run(&input)?;
        if let Some(limit) = self.edit.limit.filter(|l| out.changed > *l) {
            return Err(format!("That would change {} blocks. The limit is {limit}", out.changed));
        }
        let (from, to) = out.bounds.map_or((None, None), corners);
        let blocks = out.blocks.iter().map(|(s, n)| (values::block(*s), *n)).collect();
        let reply = Edited { changed: out.changed, from, to, blocks, names: out.names, ..Default::default() };
        let clipboard = out.clipboard.map(|c| Some(Arc::new(c)));
        let found = out.found.map(Arc::new);
        let turn = self.clipboard.as_ref().filter(|_| matches!(self.edit.action, Action::Paste { .. })).map(|c| c.turn);
        let step = Step::new(&input.world, out.sections, out.nbt, out.biomes, out.entities, out.clear, turn);
        let done = Done { step: (!step.is_empty()).then_some(step), reply, clipboard, found };
        drop_later(input.world);
        Ok(done)
    }
}

/// Whether an edit can take long although it looks at few blocks, so that no tick may do it: there is something to
/// generate, it does the same many times over, or a formula says how long it takes.
fn takes_long(e: &Edit) -> bool {
    fn calculates(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::String(s) => atomic_edit::may_calculate(s),
            serde_json::Value::Array(l) => l.iter().any(calculates),
            serde_json::Value::Object(o) => o.values().any(calculates),
            _ => false,
        }
    }
    match &e.action {
        Action::Regenerate { .. } | Action::Forest { .. } | Action::Plant { .. } | Action::Caves { .. } => true,
        Action::Generate { .. } | Action::GenerateBiome { .. } | Action::Deform { .. } => true,
        Action::Line { .. } | Action::Ore { .. } | Action::Smooth { .. } => true,
        a => {
            e.mask.as_deref().is_some_and(atomic_edit::may_calculate)
                || serde_json::to_value(a).map_or(true, |v| calculates(&v))
        }
    }
}

/// Whether block entities of the region go somewhere else, too.
fn wants_data(a: &Action) -> bool {
    matches!(a, Action::Copy { .. } | Action::Cut { .. } | Action::Move { .. } | Action::Stack { .. })
}

fn wants_entities(a: &Action) -> bool {
    match a {
        Action::Copy { entities, .. } | Action::Cut { entities, .. } | Action::Move { entities, .. } | Action::Stack { entities, .. } => *entities,
        _ => false,
    }
}

/// Chests of structures and the like, which are only part of the game once somebody touches them.
fn add_generated(w: &mut Frozen, region: &Shape) {
    let (a, b) = region.bounds().chunks();
    for c in (a.x..=b.x).flat_map(|x| (a.z..=b.z).map(move |z| ChunkPos::new(x, z))) {
        for e in &w.base(c).block_entities {
            let p = [e.pos.x, e.pos.y, e.pos.z];
            if region.has(p) {
                w.nbt.entry(p).or_insert_with(|| e.nbt.as_str().into());
            }
        }
    }
}

impl Edits {
    /// Whether the Instance has to stay awake.
    pub(crate) fn busy(&self) -> bool {
        self.sessions.values().any(|s| !s.idle())
    }

    pub(crate) fn session(&self, name: &str) -> EditSession {
        self.sessions.get(name).map_or_else(EditSession::default, |s| EditSession {
            clipboard: s.clipboard.as_ref().map(|c| c.size),
            undo: s.undo.len() as u32,
            redo: s.redo.len() as u32,
        })
    }

    /// Forget the oldest steps when they take too much memory.
    fn trim(&mut self) {
        let mut all: usize = self.sessions.values().flat_map(|s| s.undo.iter().chain(&s.redo)).map(|s| s.bytes).sum();
        while all > KEPT {
            let oldest = self.sessions.values_mut().filter(|s| s.undo.len() > 1).min_by_key(|s| s.undo[0].at);
            let Some(step) = oldest.and_then(|s| s.undo.pop_front()) else { return };
            all = all.saturating_sub(step.bytes);
            drop_later(step);
        }
    }
}

impl TenantRuntime {
    /// Take an edit on. Whoever asked gets the answer through `back`.
    pub(crate) fn begin_edit(&self, g: &mut TenantInner, name: String, edit: Box<Edit>, dim: Dimension, back: Return) -> Result<(), Error> {
        let s = g.edits.sessions.entry(name.clone()).or_default();
        if s.queue.len() >= WAITING {
            return Err(Error::new(ErrorCode::Busy, format!("{WAITING} edits of this session are waiting already")));
        }
        s.queue.push_back(Job { edit, dim, back, began: Instant::now() });
        if s.now.is_none() {
            let end = *g.edits.until.get_or_insert_with(|| Instant::now() + GRACE + TIME);
            self.next_edit(g, &name, end);
        }
        Ok(())
    }

    /// Go on with the edits. Called once a tick.
    pub(crate) fn tick_edits(&self, g: &mut TenantInner) {
        if g.edits.sessions.is_empty() && g.edits.light.is_empty() {
            g.edits.until = None;
            return;
        }
        // Edits that began in this tick took from the same time.
        let now = Instant::now();
        let end = g.edits.until.take().unwrap_or(now + TIME).max(now + TIME / 4);
        let mut names: Vec<String> = g.edits.sessions.iter().filter(|(_, s)| !s.idle()).map(|(n, _)| n.clone()).collect();
        if !names.is_empty() {
            names.sort_unstable();
            g.edits.turn = g.edits.turn.wrapping_add(1);
            let first = g.edits.turn % names.len();
            names.rotate_left(first);
        }
        for name in names {
            self.next_edit(g, &name, end);
        }
        self.tick_light(g);
    }

    /// Everything a session can do until `end`.
    fn next_edit(&self, g: &mut TenantInner, name: &str, end: Instant) {
        loop {
            let Some(s) = g.edits.sessions.get_mut(name) else { return };
            match s.now.take() {
                None => {
                    let Some(job) = s.queue.pop_front() else { return };
                    self.start_edit(g, name, job);
                }
                Some(Now::Working(job, rx)) => match rx.recv_timeout(patience(&job, end)) {
                    Ok(done) => self.worked_out(g, name, job, done),
                    Err(RecvTimeoutError::Timeout) => {
                        s.now = Some(Now::Working(job, rx));
                        return;
                    }
                    Err(RecvTimeoutError::Disconnected) => job.back.send(Err(Error::new(ErrorCode::Failed, BROKEN))),
                },
                Some(Now::Placing(job, mut p, reply, left)) => {
                    if !g.worlds.has(job.dim.world) {
                        job.back.send(Err(Error::new(ErrorCode::Gone, "The World is gone")));
                        continue;
                    }
                    if !self.place_some(g, job.dim, &mut p, end) {
                        g.edits.sessions.entry(name.into()).or_default().now = Some(Now::Placing(job, p, reply, left));
                        return;
                    }
                    self.edit_done(g, name, job, *p, reply, left);
                }
            }
            if Instant::now() >= end {
                return;
            }
        }
    }

    fn start_edit(&self, g: &mut TenantInner, name: &str, job: Job) {
        let answer = |job: Job, why: String| job.back.send(Err(invalid(why)));
        if !g.worlds.has(job.dim.world) {
            return job.back.send(Err(Error::new(ErrorCode::Gone, "The World is gone")));
        }
        let s = g.edits.sessions.entry(name.into()).or_default();
        match job.edit.action {
            Action::Undo { times } | Action::Redo { times } => return self.go_back(g, name, job, Edited::default(), times),
            Action::ClearHistory => {
                let steps = (std::mem::take(&mut s.undo), std::mem::take(&mut s.redo));
                let edits = steps.0.len() as u32;
                drop_later(steps);
                return finish(job, Edited { edits, ..Default::default() });
            }
            _ => {}
        }
        let found = s.found.clone();
        let region = match (&job.edit.region, &found) {
            (Some(Region::Found), None) => return answer(job, "Nothing was found yet".into()),
            (Some(Region::Found), Some(f)) => Some(f.clone()),
            (Some(r), f) => match Shape::from_region(r, f.as_deref()) {
                Ok(s) => Some(Arc::new(s)),
                Err(e) => return answer(job, e),
            },
            (None, _) => None,
        };
        if let Action::RemoveEntities { kinds, named, tamed } = &job.edit.action {
            let Some(r) = region else { return answer(job, "Where?".into()) };
            let wanted = |(v, c): &(crate::vanilla::selector::EntityView, crate::vanilla::nbt::Compound)| {
                (kinds.is_empty() || kinds.iter().any(|k| k.trim_start_matches("minecraft:") == v.type_name))
                    && (*named || c.get("CustomName").is_none())
                    && (*tamed || c.get("Owner").is_none())
            };
            let gone: Vec<_> = place::entities(g, job.dim, &r).into_iter().filter(wanted).map(|(v, _)| v.uuid).collect();
            let reply = Edited { changed: gone.len() as u64, ..Default::default() };
            if gone.is_empty() {
                return finish(job, reply);
            }
            let step = Box::new(Placing::new(Step::discard(gone)));
            g.edits.sessions.entry(name.into()).or_default().now = Some(Now::Placing(job, step, reply, 0));
            return;
        }
        let clipboard = s.clipboard.clone();
        let file = matches!(
            job.edit.action,
            Action::Rotate { .. } | Action::Flip { .. } | Action::ClearClipboard | Action::Save { .. } | Action::Load { .. } | Action::DeleteFile { .. } | Action::Files
        );
        let (mut world, mut small) = (None, matches!(job.edit.action, Action::ClearClipboard));
        if !file {
            // Offsets and the like in masks may look further than the region.
            let reach = 2;
            let area = match area(&job.edit.action, region.as_deref(), clipboard.as_deref(), reach) {
                Ok(a) => a,
                Err(e) => return answer(job, e),
            };
            let mut frozen = Frozen::of(g.world_for_mut(job.dim), area);
            let area = area.meet(frozen.world());
            let (a, b) = area.chunks();
            let heavy = takes_long(&job.edit);
            let source = frozen.source.clone();
            small = !heavy
                && area.volume() <= AT_ONCE
                && (a.x..=b.x).all(|x| (a.z..=b.z).all(|z| source.cached(ChunkPos::new(x, z)).is_some()));
            if let Some(r) = &region {
                if wants_data(&job.edit.action) {
                    let inside = |p: &BlockPos| r.has([p.x, p.y, p.z]);
                    let places: Vec<BlockPos> = g.block_entities.iter().filter(|(k, _)| k.0 == job.dim && inside(&k.1)).map(|(k, _)| k.1).collect();
                    for p in places {
                        if let Some(c) = be_nbt(g, job.dim, p) {
                            frozen.nbt.insert([p.x, p.y, p.z], to_snbt(&Tag::Compound(c)).into());
                        }
                    }
                }
                if wants_entities(&job.edit.action) {
                    frozen.entities = place::entities(g, job.dim, r).into_iter().map(|(v, c)| ([v.pos.0, v.pos.1, v.pos.2], to_snbt(&Tag::Compound(c)).into())).collect();
                }
            }
            world = Some(frozen);
        }
        let root = self.home.as_ref().map(|h| h.layout.root.clone()).unwrap_or_default();
        let task = Task { edit: job.edit.clone(), region, clipboard, world, root, seed: job.edit.seed.unwrap_or_else(rand::random) };
        if small {
            let done = catch_unwind(AssertUnwindSafe(|| task.run())).unwrap_or_else(|_| Err(BROKEN.into()));
            return self.worked_out(g, name, job, done);
        }
        let (tx, rx) = channel();
        pool().spawn(move || drop(tx.send(task.run())));
        g.edits.sessions.entry(name.into()).or_default().now = Some(Now::Working(job, rx));
    }

    fn worked_out(&self, g: &mut TenantInner, name: &str, job: Job, done: Result<Done, String>) {
        let done = match done {
            Ok(d) => d,
            Err(e) => return job.back.send(Err(invalid(e))),
        };
        let s = g.edits.sessions.entry(name.into()).or_default();
        if let Some(c) = done.clipboard {
            drop_later(std::mem::replace(&mut s.clipboard, c));
        }
        if done.found.is_some() {
            s.found = done.found;
        }
        match done.step {
            None => finish(job, done.reply),
            Some(step) => s.now = Some(Now::Placing(job, Box::new(Placing::new(step)), done.reply, 0)),
        }
    }

    /// Undo or redo one more step, if there is one.
    fn go_back(&self, g: &mut TenantInner, name: &str, job: Job, mut reply: Edited, left: u32) {
        let s = g.edits.sessions.entry(name.into()).or_default();
        let redo = matches!(job.edit.action, Action::Redo { .. });
        // A step of a World that is gone cannot be undone.
        let step = loop {
            let step = if left == 0 { None } else if redo { s.redo.pop() } else { s.undo.pop_back() };
            match step {
                Some(step) if !g.worlds.has(step.dim.world) => drop_later(step),
                step => break step,
            }
        };
        let Some(step) = step else { return finish(job, reply) };
        reply.edits += 1;
        reply.changed += step.changed;
        let job = Job { dim: step.dim, ..job };
        s.now = Some(Now::Placing(job, Box::new(Placing::new(step)), reply, left - 1));
    }

    fn edit_done(&self, g: &mut TenantInner, name: &str, job: Job, p: Placing, reply: Edited, left: u32) {
        let back = p.finish(job.dim);
        let s = g.edits.sessions.entry(name.into()).or_default();
        match job.edit.action {
            Action::Undo { .. } => s.redo.push(back),
            Action::Redo { .. } => s.undo.push_back(back),
            _ if job.edit.history => {
                if !s.redo.is_empty() {
                    drop_later(std::mem::take(&mut s.redo));
                }
                s.undo.push_back(back);
                if s.undo.len() > STEPS {
                    drop_later(s.undo.pop_front());
                }
                g.edits.trim();
            }
            _ => drop_later(back),
        }
        match job.edit.action {
            Action::Undo { .. } | Action::Redo { .. } => self.go_back(g, name, job, reply, left),
            _ => finish(job, reply),
        }
    }

    /// For tests and measuring: whether edits are still under way.
    pub fn is_editing(&self) -> bool {
        let g = self.inner.lock();
        g.edits.busy() || g.edits.light.values().any(|l| !l.idle())
    }
}

/// How much longer a tick may wait for an edit, which is nothing after its first few milliseconds.
fn patience(job: &Job, end: Instant) -> Duration {
    (job.began + GRACE).min(end).saturating_duration_since(Instant::now())
}

fn finish(job: Job, mut reply: Edited) {
    reply.millis = job.began.elapsed().as_secs_f64() * 1000.0;
    job.back.send(serde_json::to_value(reply).map_err(|e| Error::new(ErrorCode::Failed, e.to_string())));
}
