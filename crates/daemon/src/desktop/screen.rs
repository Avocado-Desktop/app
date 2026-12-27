//! Locks the profile together with the screen.
use std::{num::NonZero, sync::Arc};

use futures::StreamExt;
use zbus::{Connection, MatchRule, MessageStream, message::Type};

use crate::{profiles::Profiles, protocol::ProfileRequest};

/// What desktops send on the bus of the session when the screen is locked, and again when it is unlocked.
const SAVERS: [&str; 2] = ["org.freedesktop.ScreenSaver", "org.gnome.ScreenSaver"];

pub fn follow(session: Connection, profiles: Arc<Profiles>) {
    for interface in SAVERS {
        listen(session.clone(), interface, "ActiveChanged", profiles.clone());
    }
    tokio::spawn(async move {
        match Connection::system().await {
            // From logind, for desktops that only do what it says
            Ok(system) => listen(system, "org.freedesktop.login1.Session", "Lock", profiles),
            Err(error) => tracing::info!("No system bus, so no word from logind: {error}"),
        }
    });
}

fn listen(bus: Connection, interface: &'static str, member: &'static str, profiles: Arc<Profiles>) {
    tokio::spawn(async move {
        let rule = MatchRule::builder().msg_type(Type::Signal).interface(interface).member(member).build();
        let signals = match rule {
            Ok(rule) => MessageStream::for_match_rule(rule, &bus, NonZero::new(8)).await,
            Err(error) => Err(error),
        };
        let mut signals = match signals {
            Ok(signals) => signals,
            Err(error) => return tracing::warn!("The lock of the screen can't be followed: {error}"),
        };
        while let Some(signal) = signals.next().await {
            // logind says nothing with it
            let locked = signal.is_ok_and(|signal| signal.body().deserialize::<bool>().unwrap_or(true));
            if locked {
                // Refused without a PIN
                let _ = profiles.obey(ProfileRequest::Lock).await;
            }
        }
    });
}
