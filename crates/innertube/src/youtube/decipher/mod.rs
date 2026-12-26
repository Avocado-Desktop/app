//! Signs stream addresses with the functions of YouTube's own player script.
//!
//! Ported from YouTube.js (<https://github.com/LuanRT/YouTube.js>), MIT License, Copyright (c) LuanRT.
//! The script is parsed, the one function that signs addresses is cut out of it together with everything it
//! refers to, and only that part is ever run.
mod extract;
mod matchers;
mod runtime;
mod safety;
mod script;

pub use extract::{Reduced, reduce};
pub use runtime::Runtime;

use url::Url;

use super::js::JsError;

#[derive(Debug, Clone, thiserror::Error)]
pub enum DecipherError {
    #[error("the player script could not be parsed: {0}")]
    Parse(String),
    #[error("the player script has changed shape: no {0}")]
    Shape(&'static str),
    #[error("the player script failed: {0}")]
    Script(String),
    #[error("the player script failed: {0}")]
    Engine(#[from] JsError),
    #[error("the stream address is not valid")]
    Address,
}

/// What the player script makes of the `n` parameter and the signature of an address.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
pub struct Signed {
    pub n: Option<String>,
    pub sig: Option<String>,
}

/// Where a format is streamed from, as the API states it.
pub enum Address<'a> {
    Url(&'a str),
    /// `signatureCipher`: a query string holding the address, its signature and the parameter to put that in.
    Cipher(&'a str),
}

/// The address that can be downloaded from. `client_version` is that of the web client that asked for it.
pub async fn decipher(runtime: &Runtime, address: Address<'_>, client_version: &str) -> Result<Url, DecipherError> {
    let (mut url, sig, sp) = match address {
        Address::Url(url) => (parse(url)?, None, None),
        Address::Cipher(cipher) => {
            let field = |name: &str| {
                url::form_urlencoded::parse(cipher.as_bytes()).find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
            };
            let url = field("url").ok_or(DecipherError::Address)?;
            (parse(&url)?, field("s"), field("sp"))
        }
    };
    let n = query(&url, "n");
    if n.is_some() || sig.is_some() {
        let signed = runtime.sign(n.clone(), sp.clone(), sig.clone()).await?;
        if sig.is_some() {
            let sig = signed.sig.ok_or_else(|| DecipherError::Script("it returned no signature".into()))?;
            set_query(&mut url, sp.as_deref().unwrap_or("signature"), &sig);
        }
        if n.is_some() {
            // The script reports its own failures through the value
            let n =
                signed.n.filter(|n| !n.starts_with("enhanced_except_")).ok_or_else(|| DecipherError::Script("it returned no n".into()))?;
            set_query(&mut url, "n", &n);
        }
    }
    if query(&url, "c").as_deref() == Some("WEB_REMIX") {
        set_query(&mut url, "cver", client_version);
    }
    Ok(url)
}

fn parse(url: &str) -> Result<Url, DecipherError> {
    Url::parse(url).map_err(|_| DecipherError::Address)
}

fn query(url: &Url, name: &str) -> Option<String> {
    url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

/// Replaces the parameter where it is, or adds it at the end.
fn set_query(url: &mut Url, name: &str, value: &str) {
    let mut pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    match pairs.iter_mut().find(|(key, _)| key == name) {
        Some(pair) => pair.1 = value.to_owned(),
        None => pairs.push((name.to_owned(), value.to_owned())),
    }
    url.query_pairs_mut().clear().extend_pairs(pairs);
}

#[cfg(test)]
mod tests;
