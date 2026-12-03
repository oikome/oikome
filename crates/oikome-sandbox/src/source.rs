// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Data-source components. The host owns every side effect; a component sees
//! only plain values and handles for an HTTP response or a staged file.

use std::sync::Arc;
use std::time::Duration;

use wasmtime::component::{Component, Linker};
use wasmtime::{Engine, Store, StoreContextMut, StoreLimits, StoreLimitsBuilder};

use crate::{Sandbox, SandboxError, TICK};

mod bindings {
    wasmtime::component::bindgen!({
        path: "wit/source.wit",
        world: "source",
    });
}

pub use bindings::oikome::source::types::{
    FileMove, FileWrite, Header, HttpRequest, HttpResponse, Progress as FileProgress, PullResult,
};

/// The most bytes one host read or write call transfers.
pub const MAX_CHUNK: u32 = 1024 * 1024;
const MAX_HELPER_OUTPUT: usize = 4 * 1024 * 1024;

/// What one source call may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceLimits {
    /// The component's memory, in bytes.
    pub memory: usize,
    /// The longest continuous run between two host calls.
    pub execution: Duration,
    /// The largest pull result, in bytes.
    pub output: usize,
}

impl Default for SourceLimits {
    fn default() -> Self {
        Self {
            memory: 256 * 1024 * 1024,
            execution: Duration::from_secs(60),
            output: 64 * 1024 * 1024,
        }
    }
}

/// Side effects a source component may ask the node to perform.
pub trait SourceHost: Send {
    /// Start an HTTP request. The returned response contains its handle.
    fn request(&mut self, request: HttpRequest) -> Result<HttpResponse, String>;
    /// Read up to `max_len` bytes, or `None` at the end of the response.
    fn read(&mut self, id: u32, max_len: u32) -> Result<Option<Vec<u8>>, String>;
    /// Close a response early.
    fn close(&mut self, id: u32);
    /// Wait before the connector's next action.
    fn sleep(&mut self, ms: u64) -> Result<(), String>;
    /// Report user-visible progress.
    fn progress(&mut self, update: FileProgress);
    /// Start a staged file at a relative path.
    fn begin_file(&mut self, path: &str) -> Result<u32, String>;
    /// Append bytes to a staged file.
    fn append_file(&mut self, id: u32, bytes: &[u8]) -> Result<(), String>;
    /// Finish a staged file.
    fn finish_file(&mut self, id: u32) -> Result<(), String>;
    /// Abandon a staged file.
    fn abort_file(&mut self, id: u32);
}

struct Call {
    host: Box<dyn SourceHost>,
    limits: StoreLimits,
    ticks: u64,
}

fn reset(store: &mut StoreContextMut<'_, Call>) {
    let ticks = store.data().ticks;
    store.set_epoch_deadline(ticks);
}

fn result_size(result: &PullResult) -> usize {
    result
        .writes
        .iter()
        .map(|write| write.path.len())
        .sum::<usize>()
        + result
            .moves
            .iter()
            .map(|movement| movement.old_path.len() + movement.new_path.len())
            .sum::<usize>()
        + result.paths.iter().map(String::len).sum::<usize>()
        + result.cursor.as_deref().map_or(0, str::len)
        + result.summary.as_deref().map_or(0, str::len)
}

/// A compiled data-source component, with no imports beyond `source`.
#[derive(Clone)]
pub struct SourcePlugin {
    engine: Engine,
    component: Component,
    linker: Arc<Linker<Call>>,
}

impl Sandbox {
    /// Compile a source component and reject every import the world does not
    /// declare. No WASI is linked.
    pub fn source_plugin(&self, wasm: &[u8]) -> Result<SourcePlugin, SandboxError> {
        let component = Component::new(self.engine(), wasm)
            .map_err(|e| SandboxError::Load(format!("{e:#}")))?;
        let engine = self.engine();
        let mut linker: Linker<Call> = Linker::new(engine);
        let mut network = linker
            .instance("oikome:source/network@1.0.0")
            .map_err(|e| SandboxError::Load(format!("{e:#}")))?;
        network
            .func_wrap("request", |mut store, (request,): (HttpRequest,)| {
                let result = store.data_mut().host.request(request);
                reset(&mut store);
                Ok((result,))
            })
            .and_then(|_| {
                network.func_wrap("http-read", |mut store, (id, max_len): (u32, u32)| {
                    let result = store.data_mut().host.read(id, max_len.min(MAX_CHUNK));
                    reset(&mut store);
                    Ok((result,))
                })
            })
            .and_then(|_| {
                network.func_wrap("http-close", |mut store, (id,): (u32,)| {
                    store.data_mut().host.close(id);
                    reset(&mut store);
                    Ok(())
                })
            })
            .map_err(|e| SandboxError::Load(format!("{e:#}")))?;

        let mut output = linker
            .instance("oikome:source/output@1.0.0")
            .map_err(|e| SandboxError::Load(format!("{e:#}")))?;
        output
            .func_wrap(
                "report-progress",
                |mut store, (update,): (FileProgress,)| {
                    store.data_mut().host.progress(update);
                    reset(&mut store);
                    Ok(())
                },
            )
            .and_then(|_| {
                output.func_wrap("begin-file", |mut store, (path,): (String,)| {
                    let result = store.data_mut().host.begin_file(&path);
                    reset(&mut store);
                    Ok((result,))
                })
            })
            .and_then(|_| {
                output.func_wrap("append-file", |mut store, (id, bytes): (u32, Vec<u8>)| {
                    let result = if bytes.len() > MAX_CHUNK as usize {
                        Err("a file chunk is larger than 1 MiB".to_string())
                    } else {
                        store.data_mut().host.append_file(id, &bytes)
                    };
                    reset(&mut store);
                    Ok((result,))
                })
            })
            .and_then(|_| {
                output.func_wrap("finish-file", |mut store, (id,): (u32,)| {
                    let result = store.data_mut().host.finish_file(id);
                    reset(&mut store);
                    Ok((result,))
                })
            })
            .and_then(|_| {
                output.func_wrap("abort-file", |mut store, (id,): (u32,)| {
                    store.data_mut().host.abort_file(id);
                    reset(&mut store);
                    Ok(())
                })
            })
            .map_err(|e| SandboxError::Load(format!("{e:#}")))?;

        linker
            .instance("oikome:source/runtime@1.0.0")
            .map_err(|e| SandboxError::Load(format!("{e:#}")))?
            .func_wrap("sleep", |mut store, (ms,): (u64,)| {
                let result = store.data_mut().host.sleep(ms);
                reset(&mut store);
                Ok((result,))
            })
            .map_err(|e| SandboxError::Load(format!("{e:#}")))?;

        linker
            .instantiate_pre(&component)
            .map_err(|e| SandboxError::Load(format!("{e:#}")))?;
        Ok(SourcePlugin {
            engine: engine.clone(),
            component,
            linker: Arc::new(linker),
        })
    }

    fn engine(&self) -> &Engine {
        &self.engine
    }
}

impl SourcePlugin {
    fn call<T>(
        &self,
        host: Box<dyn SourceHost>,
        limits: SourceLimits,
        invoke: impl FnOnce(
            &bindings::Source,
            &mut Store<Call>,
        ) -> Result<Result<T, String>, wasmtime::Error>,
    ) -> Result<T, SandboxError> {
        let ticks = (limits.execution.as_millis() / TICK.as_millis()).max(1) as u64;
        let call = Call {
            host,
            limits: StoreLimitsBuilder::new()
                .memory_size(limits.memory)
                .instances(16)
                .memories(16)
                .tables(16)
                .trap_on_grow_failure(true)
                .build(),
            ticks,
        };
        let mut store = Store::new(&self.engine, call);
        store.limiter(|call| &mut call.limits);
        store.set_epoch_deadline(ticks + 1);
        store.epoch_deadline_trap();
        let failed = |e: wasmtime::Error| {
            let text = format!("{e:#}");
            if matches!(
                e.downcast_ref::<wasmtime::Trap>(),
                Some(wasmtime::Trap::Interrupt)
            ) {
                SandboxError::Time(limits.execution)
            } else if text.contains("forcing trap when growing memory")
                || text.contains("memory minimum size")
                || matches!(
                    e.downcast_ref::<wasmtime::Trap>(),
                    Some(wasmtime::Trap::AllocationTooLarge)
                )
            {
                SandboxError::Memory(limits.memory / 1024 / 1024)
            } else {
                SandboxError::Trap(text)
            }
        };
        let instance = bindings::Source::instantiate(&mut store, &self.component, &self.linker)
            .map_err(failed)?;
        invoke(&instance, &mut store)
            .map_err(failed)?
            .map_err(SandboxError::Refused)
    }

    /// Discover choices for a source picker.
    pub fn discover(
        &self,
        host: Box<dyn SourceHost>,
        config: &str,
        limits: SourceLimits,
    ) -> Result<String, SandboxError> {
        let result = self.call(host, limits, |instance, store| {
            instance.call_discover(store, config)
        })?;
        if result.len() > MAX_HELPER_OUTPUT {
            return Err(SandboxError::Output(MAX_HELPER_OUTPUT / 1024 / 1024));
        }
        Ok(result)
    }

    /// Check a candidate source configuration.
    pub fn check(
        &self,
        host: Box<dyn SourceHost>,
        config: &str,
        limits: SourceLimits,
    ) -> Result<String, SandboxError> {
        let result = self.call(host, limits, |instance, store| {
            instance.call_check(store, config)
        })?;
        if result.len() > MAX_HELPER_OUTPUT {
            return Err(SandboxError::Output(MAX_HELPER_OUTPUT / 1024 / 1024));
        }
        Ok(result)
    }

    /// Pull one batch into host-owned staged files.
    pub fn pull(
        &self,
        host: Box<dyn SourceHost>,
        config: &str,
        cursor: Option<&str>,
        limits: SourceLimits,
    ) -> Result<PullResult, SandboxError> {
        let result = self.call(host, limits, |instance, store| {
            instance.call_pull(store, config, cursor)
        })?;
        if result_size(&result) > limits.output {
            return Err(SandboxError::Output(limits.output / 1024 / 1024));
        }
        Ok(result)
    }

    /// Summarize a previously saved cursor.
    pub fn summarize(
        &self,
        host: Box<dyn SourceHost>,
        cursor: &str,
        limits: SourceLimits,
    ) -> Result<String, SandboxError> {
        let result = self.call(host, limits, |instance, store| {
            instance.call_summarize(store, cursor)
        })?;
        if result.len() > MAX_HELPER_OUTPUT {
            return Err(SandboxError::Output(MAX_HELPER_OUTPUT / 1024 / 1024));
        }
        Ok(result)
    }
}
