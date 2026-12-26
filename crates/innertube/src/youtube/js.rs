//! Runs scripts of YouTube's with V8, by way of Deno's core. They get the language and timers: no files, no network.
use std::sync::{LazyLock, mpsc};
use std::thread;
use std::time::Duration;

use deno_core::{JsRuntime, PollEventLoopOptions, serde_v8, v8};
use serde_json::Value;
use tokio::sync::{mpsc as queue, oneshot};
use tokio::time::timeout;

/// Far more than a script needs (a second at most), so only a runaway one gets here.
const TIME_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
/// Scripts are parsed recursively, and nest deeply.
const STACK_SIZE: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JsError {
    #[error("{0}")]
    Thrown(String),
    #[error("it took too long")]
    Timeout,
    #[error("its thread has stopped")]
    Stopped,
}

struct Call {
    script: String,
    answer: oneshot::Sender<Result<Value, JsError>>,
}

/// An engine with some scripts loaded, on a thread of its own. The thread ends when this is dropped.
pub struct Engine {
    calls: queue::UnboundedSender<Call>,
    isolate: v8::IsolateHandle,
}

type Task = Box<dyn FnOnce() + Send>;
/// V8 protects its machine code per thread: only threads that descend from the one it was set up on may run any.
static ROOT: LazyLock<mpsc::Sender<Task>> = LazyLock::new(|| {
    let (tasks, received) = mpsc::channel::<Task>();
    let run = move || {
        JsRuntime::init_platform(None);
        for task in received {
            if let Err(error) = thread::Builder::new().name("script".into()).stack_size(STACK_SIZE).spawn(task) {
                tracing::error!("No thread for a script: {error}");
            }
        }
    };
    if let Err(error) = thread::Builder::new().name("scripts".into()).spawn(run) {
        tracing::error!("No thread for scripts: {error}");
    }
    tasks
});

impl Engine {
    /// Returns once the scripts have loaded.
    pub async fn start(scripts: Vec<String>) -> Result<Self, JsError> {
        let (calls, received) = queue::unbounded_channel();
        let (loaded, ready) = oneshot::channel();
        let run = move || run(scripts, received, loaded);
        ROOT.send(Box::new(run)).map_err(|_| JsError::Stopped)?;
        let isolate = timeout(TIME_LIMIT, ready).await.map_err(|_| JsError::Timeout)?.map_err(|_| JsError::Stopped)??;
        Ok(Self { calls, isolate })
    }

    /// Calls a global function, and waits for what it promises.
    pub async fn call(&self, function: &str, arguments: &[Value]) -> Result<Value, JsError> {
        // JSON is JavaScript, so values can't become anything but values
        let arguments: Vec<_> = arguments.iter().map(Value::to_string).collect();
        let script = format!("{function}({})", arguments.join(", "));
        let (answer, answered) = oneshot::channel();
        self.calls.send(Call { script, answer }).map_err(|_| JsError::Stopped)?;
        match timeout(TIME_LIMIT, answered).await {
            Ok(result) => result.map_err(|_| JsError::Stopped)?,
            Err(_) => {
                self.isolate.terminate_execution();
                Err(JsError::Timeout)
            }
        }
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        // It may be in an endless loop, where it would never notice
        self.isolate.terminate_execution();
    }
}

fn run(scripts: Vec<String>, mut calls: queue::UnboundedReceiver<Call>, loaded: oneshot::Sender<Result<v8::IsolateHandle, JsError>>) {
    let Ok(tokio) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
    tokio.block_on(async move {
        let mut runtime = JsRuntime::new(Default::default());
        let isolate = runtime.v8_isolate().thread_safe_handle();
        // What Deno has beyond the language is not for them
        let last = "delete globalThis.Deno; delete globalThis.__bootstrap;".to_owned();
        for script in scripts.into_iter().chain([last]) {
            if let Err(error) = runtime.execute_script("script", script) {
                let _ = loaded.send(Err(JsError::Thrown(error.to_string())));
                return;
            }
        }
        let _ = loaded.send(Ok(isolate));
        while let Some(Call { script, answer }) = calls.recv().await {
            // Of a call before this one
            runtime.v8_isolate().cancel_terminate_execution();
            // Dropped when the caller has given up
            let _ = answer.send(evaluate(&mut runtime, script).await);
        }
    });
}

async fn evaluate(runtime: &mut JsRuntime, script: String) -> Result<Value, JsError> {
    let thrown = |error: String| JsError::Thrown(error);
    let promise = runtime.execute_script("call", script).map_err(|error| thrown(error.to_string()))?;
    let promise = runtime.resolve(promise);
    let settled = timeout(TIME_LIMIT, runtime.with_event_loop_promise(promise, PollEventLoopOptions::default()));
    let value = settled.await.map_err(|_| JsError::Timeout)?.map_err(|error| thrown(error.to_string()))?;
    deno_core::scope!(scope, runtime);
    let value = v8::Local::new(scope, value);
    if value.is_undefined() {
        return Ok(Value::Null);
    }
    serde_v8::from_v8(scope, value).map_err(|error| thrown(error.to_string()))
}
