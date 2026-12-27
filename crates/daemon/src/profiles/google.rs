//! Signing in with Google: in a window of its own, which hands over a login. It waits here until the listener chose a channel.
use std::sync::{Arc, Mutex, PoisonError};

use avocado_innertube::youtube::{Channel, Keep, Login, YouTube};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use super::Answer;
use crate::{components::Components, store::now};

/// The id of the component that shows Google's page.
const HELPER: &str = "google-login";

/// Other addresses than the real ones, for tests.
#[derive(Debug, Clone)]
pub struct Site {
    pub music: String,
    pub renewal: String,
}

/// Whose library a profile shows. After signing in again it has to be the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    /// As the site refers to the account, if it does.
    user: Option<String>,
    /// None for the first channel of an account.
    channel: Option<String>,
    handle: String,
}
impl Owner {
    /// The account counts more than the handle, which can be changed.
    fn is(&self, other: &Self) -> bool {
        self.channel == other.channel
            && match (&self.user, &other.user) {
                (Some(one), Some(other)) => one == other,
                _ => self.handle == other.handle,
            }
    }
}

pub struct Google {
    components: Components,
    site: Option<Site>,
    /// Held while the window is open.
    signing_in: tokio::sync::Mutex<()>,
    cancelled: Notify,
    waiting: Mutex<Option<Waiting>>,
}
struct Waiting {
    youtube: YouTube,
    user: Option<String>,
    channels: Vec<Channel>,
}

impl Google {
    pub fn new(components: Components, site: Option<Site>) -> Self {
        let (signing_in, cancelled, waiting) = Default::default();
        Self { components, site, signing_in, cancelled, waiting }
    }
    pub fn components(&self) -> Components {
        self.components.clone()
    }
    pub fn youtube(&self, login: Login, keep: Keep) -> YouTube {
        match &self.site {
            Some(site) => YouTube::signed_in_at(&site.music, &site.renewal, login, keep),
            None => YouTube::signed_in(login, keep),
        }
    }

    /// Shows the window, and returns the channels of who signed in. None if it was closed.
    pub async fn sign_in(&self) -> Answer<Option<Vec<Channel>>> {
        let _signing_in = self.signing_in.try_lock().map_err(|_| "The window for signing in is open already.")?;
        self.forget().await;
        let answer = tokio::select! {
            answer = self.components.help(HELPER) => answer?,
            // Dropping the other one closes the window
            () = self.cancelled.notified() => return Ok(None),
        };
        if answer["cancelled"] == true {
            return Ok(None);
        }
        // The error would quote it
        let login: Login = serde_json::from_value(answer).map_err(|_| "The window for signing in gave an answer of another shape.")?;
        let login = Login { renewed: now() / 1000, ..login };
        if !login.is_complete() {
            return Err("Google didn’t finish the sign-in. Try again.".into());
        }
        let youtube = self.youtube(login, Arc::new(|_| {}));
        let found = async {
            let channels = youtube.channels().await?;
            let access = youtube.access().await.ok_or("YouTube Music could not be reached.")?;
            Ok::<_, String>((channels, access.user))
        };
        match found.await {
            Ok((channels, user)) => {
                *self.waiting() = Some(Waiting { youtube, user, channels: channels.clone() });
                Ok(Some(channels))
            }
            Err(reason) => {
                // It may still be good for whoever has it
                Err(match end(youtube).await {
                    Some(note) => format!("{reason} {note}"),
                    None => reason,
                })
            }
        }
    }
    /// Closes the window, and ends a login that nobody chose a channel of. Returns what the listener should know if that failed.
    pub async fn cancel(&self) -> Option<String> {
        self.cancelled.notify_waiters();
        self.forget().await
    }
    async fn forget(&self) -> Option<String> {
        let waiting = self.waiting().take()?;
        end(waiting.youtube).await
    }
    fn waiting(&self) -> std::sync::MutexGuard<'_, Option<Waiting>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// The login that waits, as one of its channels. It goes on waiting.
    pub fn choose(&self, channel: usize) -> Answer<(Login, Owner)> {
        const GONE: &str = "The sign-in is gone. Sign in again.";
        let waiting = self.waiting();
        let waiting = waiting.as_ref().ok_or(GONE)?;
        let channel = waiting.channels.get(channel).ok_or(GONE)?.clone();
        let owner = Owner { user: waiting.user.clone(), channel: channel.id.clone(), handle: channel.handle.clone() };
        Ok((Login { channel, ..waiting.youtube.login().ok_or(GONE)? }, owner))
    }
    /// The same for the channel that a profile had before.
    pub fn choose_again(&self, before: &Owner) -> Answer<Login> {
        let count = self.waiting().as_ref().map_or(0, |waiting| waiting.channels.len());
        let mut all = (0..count).filter_map(|at| self.choose(at).ok());
        let found = all.find(|(_, owner)| owner.is(before)).map(|(login, _)| login);
        found.ok_or_else(|| "That is another account. Sign in to the one this profile belongs to, or add a new profile for it.".into())
    }
    /// It is a profile's now.
    pub fn chosen(&self) {
        *self.waiting() = None;
    }
}
/// Nobody needs it, so Google shouldn't accept it any more either. Returns what the listener should know if it still does.
pub async fn end(youtube: YouTube) -> Option<String> {
    let reason = youtube.sign_out().await.err()?;
    tracing::warn!("A sign-in that isn't used: {reason}");
    Some(reason)
}
