//! Running the program of an add-on.
//!
//! A program is a WebAssembly module without a single import: it gets one text,
//! gives one text back, and has no way to files, to the network, to the clock
//! or to anything else of this process. What it may use of the machine is
//! limited as well: fuel for its work, time, and memory. Every call starts it
//! afresh, so it cannot keep anything from one site or person for the next.
//!
//! The module exports its `memory`, `gesso_alloc(length) -> address`, and for
//! each thing it does a function `(address, length) -> i64` that answers with
//! `address << 32 | length`. Both texts are JSON.

use serde::de::DeserializeOwned;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};
use wasmi::{
    Config, Engine, ExternType, Linker, Module, Store, StoreLimits, StoreLimitsBuilder,
    TypedResumableCall, ValType,
};

/// Work between two looks at the clock. A few milliseconds.
const SLICE: u64 = 2_000_000;
const MAX_MEMORY: usize = 64 * 1024 * 1024;
const MAX_ANSWER: usize = 16 * 1024 * 1024;
const ALLOC: &str = "gesso_alloc";

static FORBIDDEN: AtomicBool = AtomicBool::new(false);

/// No program runs in this process from here on.
pub(crate) fn forbid() {
    FORBIDDEN.store(true, Ordering::Relaxed);
}

pub(crate) fn may_run() -> bool {
    !FORBIDDEN.load(Ordering::Relaxed)
}

/// What one call may use.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub fuel: u64,
    pub time: Duration,
}

impl Limits {
    /// Somebody waits, or thousands of others are to follow.
    pub(crate) const SHORT: Self = Self {
        fuel: 200_000_000,
        time: Duration::from_millis(500),
    };
    /// Once in a while, with much to read.
    pub(crate) const LONG: Self = Self {
        fuel: 10_000_000_000,
        time: Duration::from_secs(20),
    };
}

/// Why nothing came of a call. Whoever owns the site reads it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Broken {
    #[error("Programs of add-ons are turned off on this server.")]
    Forbidden,
    #[error("The program cannot run here: {0}.")]
    Module(String),
    #[error("The program was stopped: it took too long.")]
    TooLong,
    #[error("The program failed.")]
    Failed,
    #[error("The program gave an answer that could not be read.")]
    Answer,
    /// In its own words.
    #[error("The program says: {0}")]
    Says(String),
}

static ENGINE: LazyLock<Engine> = LazyLock::new(|| {
    let mut config = Config::default();
    config
        .consume_fuel(true)
        .allow_start_fn(false)
        .ignore_custom_sections(true)
        .wasm_multi_memory(false)
        .set_max_recursion_depth(1000)
        .set_max_cached_stacks(2);
    Engine::new(&config)
});

/// A program that has been read and checked.
pub(crate) struct Machine(Module);

impl Machine {
    /// `functions` are those it has to have.
    pub(crate) fn read(wasm: &[u8], functions: &[&str]) -> Result<Self, Broken> {
        let wrong = |why: &str| Err(Broken::Module(why.to_owned()));
        let module = Module::new(&ENGINE, wasm);
        let module = module.map_err(|_| Broken::Module("it is not valid WebAssembly".into()))?;
        if let Some(import) = module.imports().next() {
            let (from, name) = (import.module(), import.name());
            let named: String = format!("{from}.{name}").chars().take(80).collect();
            return wrong(&format!("it asks for {named}, and a program gets nothing"));
        }
        if !matches!(module.get_export("memory"), Some(ExternType::Memory(_))) {
            return wrong("it does not export its memory");
        }
        let has = |name: &str, takes: &[ValType], gives: ValType| {
            matches!(module.get_export(name), Some(ExternType::Func(of))
                if of.params() == takes && of.results() == [gives])
        };
        if !has(ALLOC, &[ValType::I32], ValType::I32) {
            return wrong("it does not export gesso_alloc");
        }
        let both = [ValType::I32, ValType::I32];
        if let Some(name) = functions
            .iter()
            .find(|name| !has(name, &both, ValType::I64))
        {
            return wrong(&format!("it does not export {name}"));
        }
        Ok(Self(module))
    }

    /// Give `input` to one of its functions. Takes the thread for as long as the
    /// limits allow.
    pub(crate) fn call<T: DeserializeOwned>(
        &self,
        function: &str,
        input: &impl Serialize,
        limits: Limits,
    ) -> Result<T, Broken> {
        if !may_run() {
            return Err(Broken::Forbidden);
        }
        let input = serde_json::to_vec(input).map_err(|_| Broken::Answer)?;
        let output = Run::start(&self.0, limits)?.call(function, &input)?;
        // `{"ok": …}` or `{"error": "…"}`.
        #[derive(serde::Deserialize)]
        struct Answer<T> {
            ok: Option<T>,
            error: Option<String>,
        }
        let answer: Answer<T> = serde_json::from_slice(&output).map_err(|_| Broken::Answer)?;
        match (answer.ok, answer.error) {
            (_, Some(says)) => {
                let says = gesso_core::names::plain(&says);
                Err(Broken::Says(says.trim().chars().take(300).collect()))
            }
            (Some(ok), None) => Ok(ok),
            (None, None) => Err(Broken::Answer),
        }
    }
}

/// One call of a program, with what is left to it.
struct Run {
    store: Store<StoreLimits>,
    instance: wasmi::Instance,
    memory: wasmi::Memory,
    fuel: u64,
    until: Instant,
}

impl Run {
    fn start(module: &Module, limits: Limits) -> Result<Self, Broken> {
        let room = StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY)
            .memories(1)
            .instances(1)
            .tables(4)
            .table_elements(100_000)
            .build();
        let mut store = Store::new(&ENGINE, room);
        store.limiter(|room| room);
        // For its first memory and tables.
        store.set_fuel(SLICE).map_err(|_| Broken::Failed)?;
        let instance = Linker::new(&ENGINE)
            .instantiate_and_start(&mut store, module)
            .map_err(|_| Broken::Failed)?;
        let memory = instance.get_memory(&store, "memory");
        Ok(Self {
            memory: memory.ok_or(Broken::Failed)?,
            store,
            instance,
            fuel: limits.fuel,
            until: Instant::now() + limits.time,
        })
    }

    /// Take fuel for the next slice, at least `needed`.
    fn fill(&mut self, needed: u64) -> Result<(), Broken> {
        let next = SLICE.max(needed);
        if next > self.fuel || Instant::now() >= self.until {
            return Err(Broken::TooLong);
        }
        self.fuel -= next;
        self.store.set_fuel(next).map_err(|_| Broken::Failed)
    }

    fn run<P: wasmi::WasmParams, R: wasmi::WasmResults>(
        &mut self,
        name: &str,
        params: P,
    ) -> Result<R, Broken> {
        let function = self.instance.get_typed_func::<P, R>(&self.store, name);
        let function = function.map_err(|_| Broken::Failed)?;
        self.fill(0)?;
        let mut call = function.call_resumable(&mut self.store, params);
        loop {
            match call.map_err(|_| Broken::Failed)? {
                TypedResumableCall::Finished(result) => return Ok(result),
                // It has no host to stop it.
                TypedResumableCall::HostTrap(_) => return Err(Broken::Failed),
                TypedResumableCall::OutOfFuel(paused) => {
                    self.fill(paused.required_fuel())?;
                    call = paused.resume(&mut self.store);
                }
            }
        }
    }

    fn call(mut self, function: &str, input: &[u8]) -> Result<Vec<u8>, Broken> {
        let length = i32::try_from(input.len()).map_err(|_| Broken::Failed)?;
        let at: i32 = self.run(ALLOC, length)?;
        let to = at.cast_unsigned() as usize;
        // It may have given an address outside its own memory.
        let written = self.memory.write(&mut self.store, to, input);
        written.map_err(|_| Broken::Failed)?;
        let answer: i64 = self.run(function, (at, length))?;
        let answer = answer.cast_unsigned();
        let (from, length) = ((answer >> 32) as usize, (answer & 0xffff_ffff) as usize);
        if length > MAX_ANSWER {
            return Err(Broken::Answer);
        }
        let end = from.checked_add(length).ok_or(Broken::Answer)?;
        let memory = self.memory.data(&self.store);
        let output = memory.get(from..end).ok_or(Broken::Answer)?;
        Ok(output.to_vec())
    }
}

/// Those that ran last, by the SHA-256 of the add-on. Reading one takes longer
/// than most calls.
static READ: Mutex<Vec<(String, Arc<Machine>)>> = Mutex::new(Vec::new());
const READ_AT_MOST: usize = 4;

pub(crate) fn known(sha256: &str) -> Option<Arc<Machine>> {
    let mut all = READ.lock().unwrap_or_else(PoisonError::into_inner);
    let at = all.iter().position(|(known, _)| known == sha256)?;
    let one = all.remove(at);
    all.push(one.clone());
    Some(one.1)
}

pub(crate) fn keep(sha256: &str, machine: Machine) -> Arc<Machine> {
    let machine = Arc::new(machine);
    let mut all = READ.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(known, _)| known != sha256);
    if all.len() >= READ_AT_MOST {
        all.remove(0);
    }
    all.push((sha256.to_owned(), machine.clone()));
    machine
}

#[cfg(test)]
pub(super) mod tests;
