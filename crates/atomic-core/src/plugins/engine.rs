//! Runs WebAssembly: one module per plugin, any number of copies of it, and messages in both directions.
//! Nothing here knows what the messages are about.

use crate::disk::waited;
use atomic_plugin_api::{ABI, Error, ErrorCode, Request};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use wasmtime::{AsContextMut, Caller, Config, InstancePre, Linker, Memory, Store, StoreLimits, StoreLimitsBuilder, Trap, TypedFunc};

/// Memory one copy of a plugin can use.
pub const MEMORY_LIMIT: usize = 64 << 20;
/// How exactly time limits are kept.
const BEAT: Duration = Duration::from_millis(10);
/// The most a call can take longer because the server waited for the disk. A plugin that never ends has to be stopped.
const DISK_LIMIT: Duration = Duration::from_secs(5);

pub struct Engine {
    wasm: wasmtime::Engine,
    beating: AtomicBool,
}

/// Answers what a plugin asks while it runs.
pub trait Desk {
    fn serve(&mut self, request: Request) -> Result<Value, Error>;
}

/// A plugin that can be started.
#[derive(Clone)]
pub struct Module(InstancePre<State>);

struct State {
    limits: StoreLimits,
    desk: Option<Pointer>,
    begun: Instant,
    limit: Duration,
    /// How long the server waited for the disk during this call.
    waited: Duration,
}

/// The desk of the call that is running. It is only set, and only used, during [`Copy::call`].
struct Pointer(*mut (dyn Desk + 'static));

// A copy moves between threads with its Instance, but only while it does not run, when there is no pointer.
unsafe impl Send for Pointer {}

/// A running copy of a plugin, with a memory of its own.
pub struct Copy {
    store: Store<State>,
    memory: Memory,
    alloc: TypedFunc<u32, u32>,
    handle: TypedFunc<(u32, u32), u64>,
}

/// The copy is broken and must not be used any more.
#[derive(Debug)]
pub struct Crash(pub String);

impl Engine {
    pub fn new() -> Self {
        let mut config = Config::new();
        config.epoch_interruption(true).max_wasm_stack(256 << 10);
        let wasm = wasmtime::Engine::new(&config).expect("the host has a supported processor");
        Self { wasm, beating: AtomicBool::new(false) }
    }

    /// Begin to count time. Without plugins there is no need to.
    fn beat(&self) {
        if self.beating.swap(true, Ordering::Relaxed) {
            return;
        }
        let engine = self.wasm.weak();
        let count = move || {
            while let Some(engine) = engine.upgrade() {
                engine.increment_epoch();
                drop(engine);
                std::thread::sleep(BEAT);
            }
        };
        std::thread::Builder::new().name("atomic-plugin-clock".into()).spawn(count).expect("failed to spawn a thread");
    }

    pub fn load(&self, wasm: &[u8]) -> Result<Module, String> {
        self.beat();
        let module = wasmtime::Module::new(&self.wasm, wasm).map_err(|e| format!("this is no WebAssembly module: {e:#}"))?;
        for export in ["memory", "atomic_abi", "atomic_alloc", "atomic_handle"] {
            if module.get_export(export).is_none() {
                return Err(format!("it does not export {export}. Does it call atomic_sdk::plugin!(setup)?"));
            }
        }
        let mut linker = Linker::<State>::new(&self.wasm);
        linker.func_wrap("atomic", "call", serve).map_err(|e| e.to_string())?;
        let ready = linker.instantiate_pre(&module).map_err(|e| {
            format!("it needs something this server does not have. Plugins are built for wasm32-unknown-unknown. {e:#}")
        })?;
        Ok(Module(ready))
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

fn pack(address: u32, len: usize) -> u64 {
    u64::from(address) << 32 | len as u64
}

fn unpack(answer: u64) -> (usize, usize) {
    ((answer >> 32) as usize, answer as u32 as usize)
}

/// The one function plugins can call.
fn serve(mut caller: Caller<'_, State>, address: u32, len: u32) -> wasmtime::Result<u64> {
    let memory = caller.get_export("memory").and_then(|e| e.into_memory()).ok_or_else(|| wasmtime::Error::msg("no memory"))?;
    let request = memory
        .data(&caller)
        .get(address as usize..address as usize + len as usize)
        .ok_or_else(|| wasmtime::Error::msg("the request is not in the memory"))?;
    let before = waited();
    let answer = match serde_json::from_slice::<Request>(request) {
        Ok(request) => match caller.data().desk.as_ref().map(|d| d.0) {
            // The desk outlives the call that is running, and nobody else uses it meanwhile: see `Copy::call`.
            Some(desk) => unsafe { &mut *desk }.serve(request),
            None => Err(Error::new(ErrorCode::Unavailable, "Not now")),
        },
        Err(e) => {
            let unknown = e.to_string().starts_with("unknown variant");
            Err(Error::new(if unknown { ErrorCode::Unsupported } else { ErrorCode::Invalid }, format!("The server does not understand: {e}")))
        }
    };
    let extra = waited() - before;
    if !extra.is_zero() {
        let state = caller.data_mut();
        state.waited += extra;
        let left = (state.limit + state.waited.min(DISK_LIMIT)).saturating_sub(state.begun.elapsed());
        caller.as_context_mut().set_epoch_deadline(beats(left));
    }
    let answer = serde_json::to_vec(&answer)?;
    let alloc = caller.get_export("atomic_alloc").and_then(|e| e.into_func()).ok_or_else(|| wasmtime::Error::msg("no atomic_alloc"))?;
    let at = alloc.typed::<u32, u32>(&caller)?.call(&mut caller, answer.len() as u32)?;
    memory.write(&mut caller, at as usize, &answer)?;
    Ok(pack(at, answer.len()))
}

fn crash(e: wasmtime::Error, limit: Duration) -> Crash {
    Crash(match e.downcast_ref::<Trap>() {
        Some(Trap::Interrupt) => format!("it took longer than {} ms and was stopped", limit.as_millis()),
        Some(Trap::UnreachableCodeReached) => format!("it panicked\n{e:?}"),
        _ => format!("{e:?}"),
    })
}

fn beats(limit: Duration) -> u64 {
    (limit.as_millis() / BEAT.as_millis()) as u64 + 1
}

impl Module {
    pub fn start(&self) -> Result<Copy, String> {
        let limits = StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).trap_on_grow_failure(true).build();
        let mut store = Store::new(self.0.module().engine(), State { limits, desk: None, begun: Instant::now(), limit: Duration::ZERO, waited: Duration::ZERO });
        store.limiter(|s| &mut s.limits);
        store.set_epoch_deadline(beats(Duration::from_secs(1)));
        let instance = self.0.instantiate(&mut store).map_err(|e| format!("it cannot start: {e:#}"))?;
        let missing = |e: wasmtime::Error| format!("one of its exports has another type: {e:#}");
        let abi = instance.get_typed_func::<(), i32>(&mut store, "atomic_abi").map_err(missing)?;
        let abi = abi.call(&mut store, ()).map_err(|e| format!("{e:#}"))?;
        if abi != ABI {
            let advice = if abi > ABI { "Update the server" } else { "Build the plugin again with a newer atomic-sdk" };
            return Err(format!("it was built for version {abi} of the plugin interface, and this server speaks {ABI}. {advice}"));
        }
        Ok(Copy {
            memory: instance.get_memory(&mut store, "memory").ok_or("memory is no memory")?,
            alloc: instance.get_typed_func(&mut store, "atomic_alloc").map_err(missing)?,
            handle: instance.get_typed_func(&mut store, "atomic_handle").map_err(missing)?,
            store,
        })
    }
}

impl Copy {
    /// Give the plugin a message, serve what it asks for meanwhile, and get its answer.
    pub fn call(&mut self, desk: &mut dyn Desk, message: &[u8], limit: Duration) -> Result<Result<Value, Error>, Crash> {
        let desk: *mut (dyn Desk + '_) = desk;
        // Only the lifetime changes. The pointer is gone before this function returns, whatever happens.
        self.store.data_mut().desk = Some(Pointer(unsafe { std::mem::transmute::<*mut (dyn Desk + '_), *mut (dyn Desk + 'static)>(desk) }));
        let state = self.store.data_mut();
        (state.begun, state.limit, state.waited) = (Instant::now(), limit, Duration::ZERO);
        self.store.set_epoch_deadline(beats(limit));
        let answer = self.exchange(message);
        self.store.data_mut().desk = None;
        answer.map_err(|e| crash(e, limit))
    }

    fn exchange(&mut self, message: &[u8]) -> wasmtime::Result<Result<Value, Error>> {
        let at = self.alloc.call(&mut self.store, message.len() as u32)?;
        self.memory.write(&mut self.store, at as usize, message)?;
        let (from, len) = unpack(self.handle.call(&mut self.store, (at, message.len() as u32))?);
        let answer = self
            .memory
            .data(&self.store)
            .get(from..from + len)
            .ok_or_else(|| wasmtime::Error::msg("the answer is not in the memory"))?;
        serde_json::from_slice(answer).map_err(|e| wasmtime::Error::msg(format!("its answer makes no sense: {e}")))
    }

    /// Bytes of memory in use.
    pub fn memory(&self) -> usize {
        self.memory.data_size(&self.store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plugin nobody compiled from Rust: it hands its message on as a request and answers with the answer.
    const ECHO: &str = r#"(module
        (import "atomic" "call" (func $call (param i32 i32) (result i64)))
        (memory (export "memory") 1)
        (global $free (mut i32) (i32.const 1024))
        (func (export "atomic_abi") (result i32) (i32.const 1))
        (func (export "atomic_alloc") (param $len i32) (result i32)
            (global.get $free)
            (global.set $free (i32.add (global.get $free) (local.get $len))))
        (func (export "atomic_handle") (param $at i32) (param $len i32) (result i64)
            (if (i32.eq (i32.load8_u (local.get $at)) (i32.const 33)) (then (unreachable)))
            (if (i32.eq (i32.load8_u (local.get $at)) (i32.const 63)) (then (loop $on (br $on))))
            (if (i32.eq (i32.load8_u (local.get $at)) (i32.const 43)) (then (drop (memory.grow (i32.const 2000)))))
            (call $call (local.get $at) (local.get $len))))"#;

    struct Clerk(Vec<String>);

    impl Desk for Clerk {
        fn serve(&mut self, request: Request) -> Result<Value, Error> {
            self.0.push(format!("{request:?}"));
            Ok(7.into())
        }
    }

    fn echo() -> Copy {
        Engine::new().load(&wat::parse_str(ECHO).unwrap()).unwrap().start().unwrap()
    }

    #[test]
    fn messages_go_both_ways() {
        let (mut copy, mut clerk) = (echo(), Clerk(Vec::new()));
        let limit = Duration::from_millis(100);
        assert_eq!(copy.call(&mut clerk, br#"{"op":"now"}"#, limit).unwrap(), Ok(7.into()));
        assert_eq!(clerk.0, ["Now"]);
        let unknown = copy.call(&mut clerk, br#"{"op":"fly_to_the_moon"}"#, limit).unwrap().unwrap_err();
        assert_eq!(unknown.code, ErrorCode::Unsupported);
        let bad = copy.call(&mut clerk, br#"{"op":"wait"}"#, limit).unwrap().unwrap_err();
        assert_eq!(bad.code, ErrorCode::Invalid);
        assert_eq!(clerk.0.len(), 1);
    }

    #[test]
    fn crashes_and_endless_loops_are_caught() {
        let limit = Duration::from_millis(50);
        let mut clerk = Clerk(Vec::new());
        assert!(echo().call(&mut clerk, b"!", limit).unwrap_err().0.contains("panicked"));
        let begun = std::time::Instant::now();
        assert!(echo().call(&mut clerk, b"?", limit).unwrap_err().0.contains("longer than 50 ms"));
        assert!(begun.elapsed() < Duration::from_secs(2));
        assert!(echo().call(&mut clerk, b"+", limit).is_err(), "more memory than allowed");
    }

    #[test]
    fn waiting_for_the_disk_is_not_the_time_of_the_plugin() {
        /// Takes 150 ms for every answer, on the disk or not.
        struct Slow(bool);
        impl Desk for Slow {
            fn serve(&mut self, _: Request) -> Result<Value, Error> {
                let nap = || std::thread::sleep(Duration::from_millis(150));
                if self.0 { crate::disk::waiting(nap) } else { nap() }
                Ok(Value::Null)
            }
        }
        // Asks, and then goes on for ever if the message begins with a space.
        let on = "(call $call (local.get $at) (local.get $len))";
        let text = ECHO.replace(on, &format!("{on} (if (i32.eq (i32.load8_u (local.get $at)) (i32.const 32)) (then (loop $on (br $on))))"));
        let copy = || Engine::new().load(&wat::parse_str(&text).unwrap()).unwrap().start().unwrap();
        let limit = Duration::from_millis(50);
        assert!(copy().call(&mut Slow(true), br#"{"op":"now"}"#, limit).unwrap().is_ok());
        assert!(copy().call(&mut Slow(false), br#"{"op":"now"}"#, limit).is_err());
        let begun = Instant::now();
        assert!(copy().call(&mut Slow(true), br#" {"op":"now"}"#, limit).unwrap_err().0.contains("longer than 50 ms"));
        assert!(begun.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn what_is_no_plugin_is_refused() {
        let engine = Engine::new();
        let load = |text: &str| engine.load(&wat::parse_str(text).unwrap()).err().unwrap_or_default();
        assert!(engine.load(b"hello").err().unwrap().contains("no WebAssembly"));
        assert!(load("(module (memory (export \"memory\") 1))").contains("atomic_abi"));
        let wasi = ECHO.replacen("(memory", "(import \"wasi_snapshot_preview1\" \"fd_write\" (func))\n(memory", 1);
        assert!(load(&wasi).contains("wasm32-unknown-unknown"));
        let newer = ECHO.replace("(i32.const 1))\n        (func (export \"atomic_alloc\")", "(i32.const 2))\n        (func (export \"atomic_alloc\")");
        assert!(engine.load(&wat::parse_str(newer).unwrap()).unwrap().start().err().unwrap().contains("Update the server"));
    }
}
