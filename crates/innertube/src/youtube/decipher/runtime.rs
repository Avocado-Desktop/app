//! Runs a reduced player script on a thread of its own, since the engine can't be moved between threads.
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use boa_engine::{Context, JsError, JsValue, Source, js_string};
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::{DecipherError, Signed};

/// Far more than a script needs (well under a second), so only a runaway one gets here.
const TIME_LIMIT: Duration = Duration::from_secs(10);
const LOOP_LIMIT: u64 = 5_000_000;
const RECURSION_LIMIT: usize = 512;
/// The engine parses and compiles recursively, and the script nests deeply.
const STACK_SIZE: usize = 16 * 1024 * 1024;

/// Has the signing function build an address, then calls whatever turns that into text, which is when `n` changes.
const SIGN: &str = r#"(function (build, n, sp, s) {
  const url = build("https://ytjs.googlevideo.com/videoplayback?expire=1234567890&n=" + encodeURIComponent(n), sp, s);
  for (const name of Object.getOwnPropertyNames(Object.getPrototypeOf(url))) {
    if (["constructor", "clone", "set", "get"].includes(name)) continue;
    if (typeof url[name] === "function") url[name]();
  }
  const read = (name) => {
    const value = url.get(name);
    return value ? decodeURIComponent(value) : undefined;
  };
  return [read("n"), read(sp)];
})"#;

struct Job {
    n: String,
    sp: String,
    sig: String,
    answer: oneshot::Sender<Result<Signed, DecipherError>>,
}

/// The thread ends when this is dropped.
pub struct Runtime {
    jobs: mpsc::Sender<Job>,
}

impl Runtime {
    /// Returns once the script has loaded.
    pub async fn start(script: String) -> Result<Self, DecipherError> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (loaded, ready) = oneshot::channel();
        thread::Builder::new()
            .name("player-script".into())
            .stack_size(STACK_SIZE)
            .spawn(move || {
                let mut engine = match Engine::load(&script) {
                    Ok(engine) => engine,
                    Err(error) => {
                        let _ = loaded.send(Err(error));
                        return;
                    }
                };
                drop(script);
                let _ = loaded.send(Ok(()));
                for job in queue {
                    let signed = engine.sign(&job);
                    let _ = job.answer.send(signed);
                }
            })
            .map_err(|error| DecipherError::Script(error.to_string()))?;
        answer(ready).await?;
        Ok(Self { jobs })
    }

    pub async fn sign(&self, n: Option<String>, sp: Option<String>, sig: Option<String>) -> Result<Signed, DecipherError> {
        let (sender, receiver) = oneshot::channel();
        let job =
            Job { n: n.unwrap_or_default(), sp: sp.unwrap_or_else(|| "signature".into()), sig: sig.unwrap_or_default(), answer: sender };
        self.jobs.send(job).map_err(|_| stopped())?;
        answer(receiver).await
    }
}

async fn answer<T>(receiver: oneshot::Receiver<Result<T, DecipherError>>) -> Result<T, DecipherError> {
    match timeout(TIME_LIMIT, receiver).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(stopped()),
        Err(_) => Err(DecipherError::Timeout),
    }
}

fn stopped() -> DecipherError {
    DecipherError::Script("its thread has stopped".into())
}

struct Engine {
    context: Context,
    build: JsValue,
    sign: JsValue,
}

impl Engine {
    fn load(script: &str) -> Result<Self, DecipherError> {
        let mut context = Context::default();
        let limits = context.runtime_limits_mut();
        limits.set_loop_iteration_limit(LOOP_LIMIT);
        limits.set_recursion_limit(RECURSION_LIMIT);
        let build = context.eval(Source::from_bytes(script)).map_err(failed)?;
        let sign = context.eval(Source::from_bytes(SIGN)).map_err(failed)?;
        Ok(Self { context, build, sign })
    }

    fn sign(&mut self, job: &Job) -> Result<Signed, DecipherError> {
        let context = &mut self.context;
        let text = |text: &str| JsValue::from(js_string!(text));
        let arguments = [self.build.clone(), text(&job.n), text(&job.sp), text(&job.sig)];
        let sign = self.sign.as_callable().ok_or_else(stopped)?;
        let result = sign.call(&JsValue::undefined(), &arguments, context).map_err(failed)?;
        let result = result.as_object().ok_or_else(stopped)?;
        let mut read = |index: u32| {
            let value = result.get(index, context).map_err(failed)?;
            Ok(value.as_string().map(|it| it.to_std_string_escaped()))
        };
        Ok(Signed { n: read(0)?, sig: read(1)? })
    }
}

fn failed(error: JsError) -> DecipherError {
    DecipherError::Script(error.to_string())
}
