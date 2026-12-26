//! Runs a reduced player script.
use serde::Deserialize;
use serde_json::json;

use super::{DecipherError, Signed};
use crate::youtube::js::Engine;

/// Has the signing function build an address, then calls whatever turns that into text, which is when `n` changes.
const SIGN: &str = r#"(() => {
  let build;
  globalThis.loadPlayer = (script) => { build = (0, eval)(script); };
  globalThis.signAddress = (n, sp, s) => {
    const url = build("https://ytjs.googlevideo.com/videoplayback?expire=1234567890&n=" + encodeURIComponent(n), sp, s);
    for (const name of Object.getOwnPropertyNames(Object.getPrototypeOf(url))) {
      if (["constructor", "clone", "set", "get"].includes(name)) continue;
      if (typeof url[name] === "function") url[name]();
    }
    const read = (name) => {
      const value = url.get(name);
      return value ? decodeURIComponent(value) : null;
    };
    return { n: read("n"), sig: read(sp) };
  };
})()"#;

pub struct Runtime(Engine);

impl Runtime {
    /// Returns once the script has loaded.
    pub async fn start(script: String) -> Result<Self, DecipherError> {
        let engine = Engine::start(vec![SIGN.into()]).await?;
        engine.call("loadPlayer", &[script.into()]).await?;
        Ok(Self(engine))
    }

    pub async fn sign(&self, n: Option<String>, sp: Option<String>, sig: Option<String>) -> Result<Signed, DecipherError> {
        let arguments = [json!(n.unwrap_or_default()), json!(sp.as_deref().unwrap_or("signature")), json!(sig.unwrap_or_default())];
        let signed = self.0.call("signAddress", &arguments).await?;
        Signed::deserialize(signed).map_err(|error| DecipherError::Script(error.to_string()))
    }
}
