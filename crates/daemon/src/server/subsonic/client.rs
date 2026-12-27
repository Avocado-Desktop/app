//! Requests to an OpenSubsonic server. Addresses may hold the login, so neither they nor errors with them go anywhere.
use std::{fmt, time::Duration};

use avocado_innertube::server::Reply;
use md5::{Digest, Md5};
use reqwest::{
    Client as Http, RequestBuilder, StatusCode, Url,
    header::{CONTENT_TYPE, LOCATION},
    redirect::Policy,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::sync::OnceCell;
use url::form_urlencoded::Serializer;

use crate::protocol::NewLogin;

const VERSION: &str = "1.16.1";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Of error codes.
const WRONG_LOGIN: u32 = 40;
const TOKEN_REFUSED: u32 = 41;
const WRONG_KEY: u32 = 44;
const NOT_FOUND: u32 = 70;

/// Why a request brought nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    Unreachable,
    /// By the server, with its code.
    Refused(u32, String),
    /// What came isn't an answer.
    Strange,
}
pub type Result<T> = std::result::Result<T, Fault>;

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable => f.write_str("Your music server can’t be reached."),
            Self::Refused(WRONG_LOGIN, _) => f.write_str("Your music server says the user name or password is wrong."),
            Self::Refused(WRONG_KEY, _) => f.write_str("Your music server says the API key is wrong."),
            Self::Refused(NOT_FOUND, _) => f.write_str("Your music server doesn’t have this any more."),
            Self::Refused(_, message) if message.is_empty() => f.write_str("Your music server refused this."),
            Self::Refused(_, message) => write!(f, "Your music server refused this: {message}"),
            Self::Strange => f.write_str("Your music server gave an answer that Avocado doesn’t understand."),
        }
    }
}
impl From<Fault> for Reply {
    fn from(fault: Fault) -> Self {
        let message = fault.to_string();
        match fault {
            Fault::Unreachable => Self::failure(502, &message, "UNAVAILABLE"),
            Fault::Refused(NOT_FOUND, _) => Self::failure(404, &message, "NOT_FOUND"),
            Fault::Refused(WRONG_LOGIN..=WRONG_KEY, _) => Self::failure(401, &message, "UNAUTHENTICATED"),
            Fault::Refused(..) => Self::failure(403, &message, "PERMISSION_DENIED"),
            Fault::Strange => Self::failure(500, &message, "INTERNAL"),
        }
    }
}
impl Fault {
    /// Not about the server, or the login.
    pub fn is_about_one(&self) -> bool {
        matches!(self, Self::Refused(code, _) if !(WRONG_LOGIN..=WRONG_KEY).contains(code))
    }
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Refused(NOT_FOUND, _))
    }
}

/// How the server knows the listener. It is kept in the encrypted profile.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Login {
    address: Url,
    /// Empty if the server didn't say whose key it is.
    pub user: String,
    proof: Proof,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
enum Proof {
    Key(String),
    /// Made from the password, which isn't kept.
    Token {
        token: String,
        salt: String,
    },
    /// For servers that can't check a token.
    Password(String),
}
impl Login {
    /// Where it leads, for people.
    pub fn host(&self) -> String {
        let port = self.address.port().map(|port| format!(":{port}")).unwrap_or_default();
        format!("{}{port}", self.address.host_str().unwrap_or_default())
    }
    fn proofs(&self) -> Vec<(&str, String)> {
        let user = ("u", self.user.clone());
        match &self.proof {
            // With a user name too, a server has to refuse it
            Proof::Key(key) => vec![("apiKey", key.clone())],
            Proof::Token { token, salt } => vec![user, ("t", token.clone()), ("s", salt.clone())],
            Proof::Password(password) => {
                let hex: String = password.bytes().map(|byte| format!("{byte:02x}")).collect();
                vec![user, ("p", format!("enc:{hex}"))]
            }
        }
    }
    /// Nobody on the way can read it.
    fn is_private(&self) -> bool {
        let local = self.address.host_str().is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "[::1]"));
        self.address.scheme() == "https" || local
    }
}

/// What came of trying a login.
pub enum Tried {
    Works(Login),
    /// Only if it may be sent in a way that others in the network can read.
    WouldBeReadable,
}

fn address(given: &str) -> std::result::Result<Url, String> {
    let given = given.trim();
    let full = if given.contains("://") { given.to_owned() } else { format!("https://{given}") };
    let strange = || "This isn’t the address of a server. It looks like https://music.example.com.".to_owned();
    let mut url = Url::parse(&full).ok().filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host()).ok_or_else(strange)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Leave the user name and password out of the address.".into());
    }
    url.set_query(None);
    url.set_fragment(None);
    // Some people copy it with the part that programs add
    let path = url.path().trim_end_matches('/').trim_end_matches("/rest").trim_end_matches('/');
    url.set_path(&format!("{path}/"));
    Ok(url)
}

#[derive(Debug, Default, Clone, Copy)]
struct Extensions {
    /// A login needn't be in addresses, where it could end up in logs of others.
    form: bool,
    key: bool,
    lyrics: bool,
}

pub struct Client {
    http: Http,
    pub login: Login,
    extensions: OnceCell<Extensions>,
}
impl Client {
    /// # Panics
    /// If the system offers no way to make TLS connections.
    pub fn new(login: Login) -> Self {
        // To follow a redirection would take the login along to who knows where
        let http = Http::builder().user_agent("Avocado").redirect(Policy::none()).connect_timeout(TIMEOUT);
        Self { http: http.build().expect("TLS is available"), login, extensions: OnceCell::new() }
    }

    /// Finds out how the server wants to know the listener. `anyway`: even if others in the network can read it. Errors are fit to be
    /// shown.
    pub async fn sign_in(given: &NewLogin, anyway: bool) -> std::result::Result<Tried, String> {
        let address = address(&given.address)?;
        let (user, secret) = (given.user.trim().to_owned(), given.secret.0.clone());
        if secret.is_empty() || (user.is_empty() && !given.is_key) {
            return Err(if given.is_key { "Enter an API key." } else { "Enter your user name and password." }.into());
        }
        let proof = if given.is_key {
            Proof::Key(secret.trim().to_owned())
        } else {
            let salt = format!("{:032x}", rand::random::<u128>());
            let token = Md5::digest(format!("{secret}{salt}")).iter().map(|byte| format!("{byte:02x}")).collect();
            Proof::Token { token, salt }
        };
        let mut client = Self::new(Login { address, user: if given.is_key { String::new() } else { user }, proof });
        let extensions = client.greet().await?;
        if given.is_key {
            if !extensions.key {
                return Err("This server doesn’t offer API keys. Use your user name and password.".into());
            }
            if !client.login.is_private() && !anyway {
                return Ok(Tried::WouldBeReadable);
            }
        }
        match client.ping().await {
            Err(Fault::Refused(TOKEN_REFUSED, _)) if !given.is_key => {
                client.login.proof = Proof::Password(secret);
                if !client.login.is_private() && !anyway {
                    return Ok(Tried::WouldBeReadable);
                }
                client.ping().await
            }
            done => done,
        }
        .map_err(|fault| fault.to_string())?;
        if given.is_key {
            #[derive(Deserialize)]
            struct Info {
                username: String,
            }
            let info = client.get::<Info>("tokenInfo", "tokenInfo", &[]).await;
            client.login.user = info.map(|info| info.username).unwrap_or_default();
        }
        Ok(Tried::Works(client.login))
    }
    /// The first request, so its errors are about the address.
    async fn greet(&self) -> std::result::Result<Extensions, String> {
        let url = self.url("ping");
        let host = self.login.host();
        let answer = self.http.get(url.clone()).timeout(TIMEOUT).send().await.map_err(|error| {
            tracing::debug!("A new music server: {}", error.without_url());
            if url.scheme() == "https" {
                format!("No server answers at https://{host}. If yours has no HTTPS, begin its address with http://.")
            } else {
                format!("No server answers at http://{host}.")
            }
        })?;
        if answer.status().is_redirection() {
            let to = answer.headers().get(LOCATION).and_then(|to| url.join(to.to_str().ok()?).ok());
            let to = to.map(|to| to.origin().ascii_serialization()).filter(|to| *to != url.origin().ascii_serialization());
            return Err(match to {
                Some(to) => format!("This server is at another address: {to}."),
                None => format!("There is a sign-in page before the server at {host}, or it is in a folder of that address."),
            });
        }
        // Without a login it is an error, but one of the right kind
        if answer.json::<Value>().await.ok().and_then(|json| json.get("subsonic-response").cloned()).is_none() {
            return Err(format!("What answers at {host} isn’t an OpenSubsonic server."));
        }
        self.extensions().await.copied().map_err(|fault| fault.to_string())
    }

    fn url(&self, endpoint: &str) -> Url {
        let mut url = self.login.address.clone();
        url.set_path(&format!("{}rest/{endpoint}.view", self.login.address.path()));
        url.query_pairs_mut().extend_pairs([("v", VERSION), ("c", "Avocado"), ("f", "json")]);
        url
    }
    async fn extensions(&self) -> Result<&Extensions> {
        self.extensions
            .get_or_try_init(|| async {
                #[derive(Deserialize)]
                struct Extension {
                    name: String,
                }
                // Can be asked without a login. Servers from before that know nothing of it
                const LIST: &str = "openSubsonicExtensions";
                let url = self.url("getOpenSubsonicExtensions");
                let mut known = read::<Vec<Extension>>(self.http.get(url.clone()), LIST).await;
                if let Err(Fault::Refused(..)) = known {
                    // Some want one all the same, such as Gonic
                    known = read(self.http.get(with(url, self.login.proofs())), LIST).await;
                }
                let known = match known {
                    Ok(known) => known,
                    Err(Fault::Unreachable) => return Err(Fault::Unreachable),
                    Err(_) => vec![],
                };
                let has = |name: &str| known.iter().any(|extension| extension.name == name);
                Ok(Extensions { form: has("formPost"), key: has("apiKeyAuthentication"), lyrics: has("songLyrics") })
            })
            .await
    }
    pub async fn has_song_lyrics(&self) -> bool {
        self.extensions().await.is_ok_and(|extensions| extensions.lyrics)
    }

    /// Not sent yet, and without a time limit.
    pub async fn request(&self, endpoint: &str, given: &[(&str, &str)]) -> Result<RequestBuilder> {
        let mut url = self.url(endpoint);
        let proofs = self.login.proofs();
        let given = proofs.iter().map(|(name, value)| (*name, value.as_str())).chain(given.iter().copied());
        Ok(if self.extensions().await?.form {
            let form = Serializer::new(String::new()).extend_pairs(given).finish();
            self.http.post(url).header(CONTENT_TYPE, "application/x-www-form-urlencoded").body(form)
        } else {
            url.query_pairs_mut().extend_pairs(given);
            self.http.get(url)
        })
    }
    /// What stands under `name` in the answer.
    pub async fn get<T: DeserializeOwned>(&self, endpoint: &str, name: &str, given: &[(&str, &str)]) -> Result<T> {
        read(self.request(endpoint, given).await?, name).await
    }
    /// For what has no answer but that it worked.
    pub async fn tell(&self, endpoint: &str, given: &[(&str, &str)]) -> Result<()> {
        answer(self.request(endpoint, given).await?).await.map(drop)
    }
    pub async fn ping(&self) -> Result<()> {
        self.tell("ping", &[]).await
    }
}

fn with(mut url: Url, given: Vec<(&str, String)>) -> Url {
    url.query_pairs_mut().extend_pairs(given);
    url
}
async fn read<T: DeserializeOwned>(request: RequestBuilder, name: &str) -> Result<T> {
    let mut answer = answer(request).await?;
    let found = answer.get_mut(name).map(Value::take).unwrap_or_else(|| Value::Object(Default::default()));
    serde_json::from_value(found).map_err(|error| {
        tracing::warn!("{name} of the music server: {error}");
        Fault::Strange
    })
}
async fn answer(request: RequestBuilder) -> Result<Value> {
    let answer = request.timeout(TIMEOUT).send().await.map_err(|error| {
        tracing::debug!("The music server: {}", error.without_url());
        Fault::Unreachable
    })?;
    // Of what stands before the server
    if matches!(answer.status(), StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT) {
        return Err(Fault::Unreachable);
    }
    let mut json: Value = answer.json().await.map_err(|error| if error.is_timeout() { Fault::Unreachable } else { Fault::Strange })?;
    let answer = json.get_mut("subsonic-response").map(Value::take).ok_or(Fault::Strange)?;
    if answer["status"] == "ok" {
        return Ok(answer);
    }
    let error = &answer["error"];
    let code = error["code"].as_u64().and_then(|code| u32::try_from(code).ok()).unwrap_or_default();
    Err(Fault::Refused(code, error["message"].as_str().unwrap_or_default().trim().into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_understood_as_people_write_them() {
        let read = |given: &str| address(given).map(String::from);
        for (given, meant) in [
            ("music.example.com", "https://music.example.com/"),
            (" http://10.0.0.2:4533/ ", "http://10.0.0.2:4533/"),
            ("https://example.com/navidrome/rest/", "https://example.com/navidrome/"),
            ("https://example.com/app/?x=1#login", "https://example.com/app/"),
        ] {
            assert_eq!(read(given).unwrap(), meant);
        }
        assert!(read("").is_err() && read("ftp://example.com").is_err() && read("https://me:secret@example.com").is_err());
    }
}
