//! Proof-of-origin tokens, which YouTube wants to see before it sends more than the first minute of a song.
//!
//! They come from BotGuard, a program of Google's that looks at the page it runs in. Google gives an integrity token
//! for what it reports, and with that the program makes a token for any song. It runs here as it does on the site, in
//! a page by jsdom (see `page/`). The steps are from BgUtils (<https://github.com/LuanRT/BgUtils>), MIT License,
//! Copyright (c) LuanRT.
use std::io::Read;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use flate2::read::GzDecoder;
use reqwest::{Client, StatusCode, Url};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::js::{Engine, JsError};

const PAGE: &[u8] = include_bytes!("../../page/page.min.js.gz");
/// Both are the same for everybody, and part of the site.
const API_KEY: &str = "AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw";
const REQUEST_KEY: &str = "O43z0dpjhgX20SCx4KAo";
const TRIES: usize = 3;
/// What the page calls itself. Google compares: under the name of a browser, its tokens are worth nothing.
const USER_AGENT: &str = "Mozilla/5.0 (linux) AppleWebKit/537.36 (KHTML, like Gecko) jsdom/31.3.0";

#[derive(Debug, thiserror::Error)]
pub enum ProofError {
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("{0} answered {1}")]
    Status(&'static str, StatusCode),
    #[error("{0} has changed shape")]
    Shape(&'static str),
    #[error("the page is broken: {0}")]
    Page(#[from] std::io::Error),
    #[error("BotGuard failed: {0}")]
    Script(#[from] JsError),
}

/// A page in which BotGuard has passed.
struct Minter {
    page: Engine,
    until: Instant,
}

pub struct Proofs {
    http: Client,
    origin: String,
    /// Locked while it is prepared, so that songs at the same time share one.
    minter: Mutex<Option<Minter>>,
}

impl Proofs {
    pub fn new(http: Client, origin: String) -> Self {
        Self { http, origin, minter: Mutex::default() }
    }

    /// A token for one song.
    pub async fn token(&self, video_id: &str) -> Result<String, ProofError> {
        let mut minter = self.minter.lock().await;
        if let Some(ready) = minter.as_ref().filter(|it| it.until > Instant::now()) {
            match mint(&ready.page, video_id).await {
                Ok(token) => return Ok(token),
                Err(error) => tracing::warn!("Making another page, since {error}"),
            }
        }
        *minter = None;
        let mut tries = 1;
        loop {
            let made = async {
                let new = self.prepare().await?;
                let token = mint(&new.page, video_id).await?;
                Ok((new, token))
            };
            match made.await {
                Ok((new, token)) => {
                    *minter = Some(new);
                    return Ok(token);
                }
                // Every challenge is another one
                Err(ProofError::Script(error)) if tries < TRIES => tracing::info!("Trying another challenge: {error}"),
                Err(error) => return Err(error),
            }
            tries += 1;
        }
    }

    /// YouTube did not accept a token, so the next one comes from a new page.
    pub async fn discard(&self) {
        *self.minter.lock().await = None;
    }

    async fn prepare(&self) -> Result<Minter, ProofError> {
        let since = Instant::now();
        let mut script = String::new();
        GzDecoder::new(PAGE).read_to_string(&mut script)?;
        let (page, challenge) = tokio::join!(Engine::start(vec![script]), self.challenge());
        let (page, Challenge { interpreter, program, name }) = (page?, challenge?);
        let report = page.call("runBotGuard", &[interpreter.into(), program.into(), name.into()]).await?;

        let answer = self.ask("GenerateIT", &json!([REQUEST_KEY, report])).await?;
        let integrity = answer.get(0).and_then(Value::as_str);
        // Google was not convinced, which can be the challenge's fault
        let integrity = integrity.ok_or_else(|| JsError::Thrown("no integrity token".into()))?;
        let integrity = STANDARD.decode(integrity).map_err(|_| ProofError::Shape("the integrity token"))?;
        page.call("receiveIntegrity", &[json!(integrity)]).await?;

        let lifetime = answer.get(1).and_then(Value::as_u64).ok_or(ProofError::Shape("GenerateIT"))?;
        tracing::info!("BotGuard passed in {:?}, for {} minutes", since.elapsed(), lifetime / 60);
        // A new one before the old one ends
        Ok(Minter { page, until: since + Duration::from_secs(lifetime) * 9 / 10 })
    }

    async fn challenge(&self) -> Result<Challenge, ProofError> {
        let shape = || ProofError::Shape("the challenge");
        let answer = self.ask("Create", &json!([REQUEST_KEY])).await?;
        let (challenge, address) = Challenge::parse(&answer).ok_or_else(shape)?;
        let Some(address) = address else { return Ok(challenge) };
        let url = Url::parse("https://www.youtube.com").and_then(|base| base.join(&address)).map_err(|_| shape())?;
        let google = |host: &str| {
            ["google.com", "youtube.com"].iter().any(|it| host.strip_suffix(it).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
        };
        if url.scheme() != "https" || !url.host_str().is_some_and(google) {
            return Err(shape());
        }
        let response = self.http.get(url).header("user-agent", USER_AGENT).send().await?;
        if !response.status().is_success() {
            return Err(ProofError::Status("BotGuard's address", response.status()));
        }
        Ok(Challenge { interpreter: response.text().await?, ..challenge })
    }

    async fn ask(&self, method: &'static str, body: &Value) -> Result<Value, ProofError> {
        let request = self.http.post(format!("{}/api/jnn/v1/{method}", self.origin)).header("content-type", "application/json+protobuf");
        let request =
            request.header("x-goog-api-key", API_KEY).header("x-user-agent", "grpc-web-javascript/0.1").header("user-agent", USER_AGENT);
        let response = request.body(body.to_string()).send().await?;
        if !response.status().is_success() {
            return Err(ProofError::Status(method, response.status()));
        }
        serde_json::from_slice(&response.bytes().await?).map_err(|_| ProofError::Shape(method))
    }
}

async fn mint(page: &Engine, video_id: &str) -> Result<String, ProofError> {
    let token = page.call("mintToken", &[video_id.into()]).await?;
    let token: Vec<u8> = serde_json::from_value(token).map_err(|_| ProofError::Shape("the token"))?;
    Ok(URL_SAFE_NO_PAD.encode(token))
}

#[derive(Debug, PartialEq)]
struct Challenge {
    /// Of the language that the program is written in.
    interpreter: String,
    program: String,
    /// What the interpreter calls itself.
    name: String,
}
impl Challenge {
    /// Also where the interpreter is, if it isn't included.
    fn parse(answer: &Value) -> Option<(Self, Option<String>)> {
        let unscrambled;
        let fields = match answer.get(1).and_then(Value::as_str) {
            Some(scrambled) => {
                let bytes: Vec<u8> = STANDARD.decode(scrambled).ok()?.into_iter().map(|byte| byte.wrapping_add(97)).collect();
                unscrambled = serde_json::from_slice::<Value>(&bytes).ok()?;
                &unscrambled
            }
            None => answer.get(0)?,
        };
        let wrapped =
            |at: usize| fields.get(at)?.as_array()?.iter().find_map(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned);
        let text = |at: usize| fields.get(at)?.as_str().map(str::to_owned);
        let (interpreter, address) = (wrapped(1), wrapped(2));
        if interpreter.is_none() && address.is_none() {
            return None;
        }
        let address = address.filter(|_| interpreter.is_none());
        Some((Self { interpreter: interpreter.unwrap_or_default(), program: text(4)?, name: text(5)? }, address))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_come_plain_or_scrambled() {
        let fields = json!(["id", [null, "code"], [null, null], "hash", "program", "name"]);
        let expected = Challenge { interpreter: "code".into(), program: "program".into(), name: "name".into() };
        assert_eq!(Challenge::parse(&json!([fields])), Some((expected, None)));
        let scrambled: Vec<u8> = fields.to_string().bytes().map(|byte| byte.wrapping_sub(97)).collect();
        assert_eq!(Challenge::parse(&json!([null, STANDARD.encode(scrambled)])), Challenge::parse(&json!([fields])));

        let elsewhere = json!([["id", null, [null, "//www.google.com/js/th/x.js"], "hash", "program", "name"]]);
        assert_eq!(Challenge::parse(&elsewhere).unwrap().1.unwrap(), "//www.google.com/js/th/x.js");
        assert_eq!(Challenge::parse(&json!([["id", null, null, "hash", "program", "name"]])), None);
    }

    /// A stand-in for BotGuard that wants what the real one does: a page, with timers.
    #[tokio::test]
    async fn the_page_runs_a_challenge() {
        let mut script = String::new();
        GzDecoder::new(PAGE).read_to_string(&mut script).unwrap();
        let page = Engine::start(vec![script]).await.unwrap();
        assert_eq!(page.call("userAgent", &[]).await.unwrap(), USER_AGENT);
        let interpreter = r#"globalThis.guard = { a(program, ready) {
            const frame = document.createElement("iframe");
            document.body.appendChild(frame);
            const seen = [program, typeof frame.contentWindow, document.createElement("img").useMap, typeof Deno, location.href, atob("aGk=")];
            ready((report, [, , signals]) => {
                signals.push(async (integrity) => async (binding) => new Uint8Array([...integrity, ...binding]));
                setTimeout(() => report(seen.join()), 5);
            });
            return [];
        } }"#;
        let report = page.call("runBotGuard", &[interpreter.into(), "program".into(), "guard".into()]).await.unwrap();
        assert_eq!(report, "program,object,,undefined,https://www.youtube.com/,hi");
        page.call("receiveIntegrity", &[json!([251, 255])]).await.unwrap();
        assert_eq!(mint(&page, "id").await.unwrap(), "-_9pZA");
    }
}
