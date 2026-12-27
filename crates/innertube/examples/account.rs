//! Tries out a login that the sign-in window hands over, and signs out of it again. It says what works, and nothing about whose
//! login it is. The login only goes through a pipe:
//!
//! ```sh
//! electron helpers/google-login "$(mktemp -d)" | cargo run -p avocado-innertube --example account
//! ```
use std::{collections::BTreeSet, io, sync::Arc};

use avocado_innertube::youtube::{Channel, Login, YouTube};
use serde_json::{Map, Value, json};

/// The song that components are tried with.
const SONG: &str = "J7p4bzqLvCw";

fn count(node: &Value, name: &str) -> usize {
    match node {
        Value::Array(items) => items.iter().map(|item| count(item, name)).sum(),
        Value::Object(fields) => fields.iter().map(|(field, value)| usize::from(field == name) + count(value, name)).sum(),
        _ => 0,
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter("avocado_innertube=debug").with_writer(io::stderr).init();
    let mut line = String::new();
    io::stdin().read_line(&mut line).expect("stdin is readable");
    let Ok(login) = serde_json::from_str::<Login>(&line) else {
        return println!("The window was closed before the sign-in was complete.");
    };
    let names: BTreeSet<_> = login.cookies.iter().map(|cookie| cookie.name.as_str()).collect();
    println!("Cookies: {}", names.into_iter().collect::<Vec<_>>().join(", "));
    println!("Browser: {}", login.agent);
    let youtube = YouTube::signed_in(login, Arc::new(|_| {}));

    let ask = async |endpoint: &str, body: Value| {
        let body: Map<String, Value> = body.as_object().cloned().unwrap_or_default();
        youtube.forward(endpoint, body).await
    };
    let home = ask("browse", json!({ "browseId": "FEmusic_home" })).await;
    let prompts = count(&home.json, "signInEndpoint");
    println!("Home: {}, {} shelves, {prompts} prompts to sign in", home.status, count(&home.json, "musicCarouselShelfRenderer"));
    let guide = ask("guide", json!({})).await;
    println!("Side bar: {}, {} entries", guide.status, count(&guide.json, "guideEntryRenderer"));
    let liked = ask("browse", json!({ "browseId": "VLLM" })).await;
    println!("Liked songs: {}, {} shown", liked.status, count(&liked.json, "musicResponsiveListItemRenderer"));
    match youtube.channels().await {
        Ok(all) => println!("Channels: {}, {} of them with an id", all.len(), all.iter().filter(|it: &&Channel| it.id.is_some()).count()),
        Err(error) => println!("Channels: {error}"),
    }
    match youtube.access().await {
        Some(access) => println!("Account id: {}, index {}", if access.user.is_some() { "there" } else { "missing" }, access.index),
        None => println!("Account id: no access"),
    }
    match youtube.formats(SONG).await {
        Ok(found) => println!("Song: {found}"),
        Err(error) => println!("Song: {error}"),
    }
    if youtube.has_ended() {
        return println!("Google doesn’t accept this login, or not any more");
    }
    match youtube.sign_out().await {
        Ok(()) => println!("Signed out, and Google confirms it"),
        Err(error) => println!("Signing out: {error}"),
    }
}
