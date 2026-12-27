use std::sync::Arc;

use avocado_daemon::protocol::{Cover, Profile, ProfileRequest, ProfilesState};
use gpui_kit::{App, Context, EventEmitter};

use super::{stores, toast};

pub enum ProfilesEvent {
    /// Everything on screen belongs to another one.
    Switched,
    Covered,
    Uncovered,
}

/// Who can listen here and who does, as the background process tells it.
pub struct Profiles(Arc<ProfilesState>);
impl EventEmitter<ProfilesEvent> for Profiles {}
impl Profiles {
    pub fn new(state: Arc<ProfilesState>) -> Self {
        Self(state)
    }
    pub fn all(&self) -> &[Profile] {
        &self.0.profiles
    }
    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.all().iter().find(|profile| profile.id == id)
    }
    pub fn current(&self) -> Option<&Profile> {
        self.get(&self.0.current)
    }
    pub fn is_current(&self, profile: &Profile) -> bool {
        profile.id == self.0.current
    }
    /// Why nothing of the current one may be shown.
    pub fn cover(&self) -> Option<&Cover> {
        self.0.cover.as_ref()
    }
    /// Whose library the current one shows, if a server has it.
    pub fn account(&self) -> Option<&str> {
        self.0.account.as_deref()
    }
    /// Google ended its login.
    pub fn is_signed_out(&self) -> bool {
        self.0.signed_out
    }
    pub fn has_keyring(&self) -> bool {
        self.0.has_keyring
    }
    pub fn receive(&mut self, state: Arc<ProfilesState>, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.0, state);
        if self.0.current != before.current {
            cx.emit(ProfilesEvent::Switched);
        } else if self.0.cover.is_some() != before.cover.is_some() {
            cx.emit(if self.0.cover.is_some() { ProfilesEvent::Covered } else { ProfilesEvent::Uncovered });
        }
        cx.notify();
    }
}

/// For what needs no form. Says so if it didn't work.
pub fn request(request: ProfileRequest, cx: &mut App) {
    let answer = stores(cx).api.profiles(request);
    cx.spawn(async move |cx| {
        if let Err(error) = answer.await {
            cx.update(|cx| toast(error.to_string(), cx));
        }
    })
    .detach();
}
