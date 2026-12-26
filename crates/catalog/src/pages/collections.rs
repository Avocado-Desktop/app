use std::cmp::Reverse;

use serde_json::{Value, json};

use crate::build::With;
use crate::build::atoms::{browse, bullets, button, play_button, run, runs, shuffle_playlist, text, thumb, watch_playlist};
use crate::build::containers::{Carousel, carousel, message, section_list, shelf, single_column, tab};
use crate::build::items::{album_card, album_track_row, artist_card, artist_run, artist_shuffle_id, audience, song_count, track_row};
use crate::build::menus::{album_menu, artist_menu, playlist_menu, save_toggle};
use crate::library::{LIKED_ID, Library};
use crate::seed::{ARTISTS, Track, album_by_id, artist_by_id};

/// How many songs, and how long they take.
fn size<'a>(tracks: impl ExactSizeIterator<Item = &'a Track>) -> Value {
    let count = song_count(tracks.len());
    let seconds: u32 = tracks.map(|track| track.seconds).sum();
    bullets([run(&count), run(&format!("{} minutes", (seconds + 30) / 60))])
}

fn two_column(header: &Value, secondary: &Value, seed: &str) -> Value {
    json!({
        "contents": { "twoColumnBrowseResultsRenderer": {
            "tabs": [tab(section_list(vec![json!({ "musicResponsiveHeaderRenderer": header })]))],
            "secondaryContents": secondary,
        } },
        "background": thumb(seed),
    })
}

fn description(value: &str) -> Value {
    json!({ "musicDescriptionShelfRenderer": { "description": text(value) } })
}

pub fn playlist(library: &Library, id: &str) -> Option<Value> {
    let playlist = library.playlist(id)?;
    let liked = playlist.id == LIKED_ID;
    let empty = playlist.tracks.is_empty();

    let mut buttons = Vec::new();
    if library.is_own(id) {
        let edit = json!({ "playlistEditorEndpoint": { "playlistId": id } });
        buttons.push(button("Edit", edit, Some("EDIT"), "STYLE_MONO_ICON"));
    } else if !liked {
        buttons.push(save_toggle(library, id));
    }
    if !empty {
        buttons.push(play_button(&playlist.title, watch_playlist(id)));
    }
    buttons.push(playlist_menu(library, &playlist));

    let header = json!({
        "thumbnail": thumb(id),
        "title": text(&playlist.title),
        "subtitle": text("Playlist"),
        "secondSubtitle": size(playlist.tracks.iter().copied()),
    })
    .with("description", (!playlist.description.is_empty()).then(|| description(&playlist.description)))
    .with("buttons", Some(buttons.into()));

    let contents = if !empty {
        let rows: Vec<_> = playlist.tracks.iter().map(|track| track_row(library, track, Some(id), true)).collect();
        json!({ "musicPlaylistShelfRenderer": {
            "playlistId": id, "collapsedItemCount": rows.len(), "contents": rows,
        } })
    } else if liked {
        message("No liked songs yet. Tap the thumbs up on a song to add it here.")
    } else {
        message("This playlist is empty. Use “Save to playlist” in any song’s menu to fill it.")
    };
    Some(two_column(&header, &section_list(vec![contents]), id))
}

pub fn album(library: &Library, id: &str) -> Option<Value> {
    let album = album_by_id(id)?;
    let artist = album.artist;
    let header = json!({
        "thumbnail": thumb(id),
        "title": text(album.title),
        "subtitle": bullets([run("Album"), run(&album.year.to_string())]),
        "straplineTextOne": runs([artist_run(artist)]),
        "secondSubtitle": size(album.tracks().iter()),
        "buttons": [
            save_toggle(library, &album.playlist_id),
            play_button(album.title, watch_playlist(&album.playlist_id)),
            album_menu(library, album),
        ],
    });
    let rows: Vec<_> = album.tracks().iter().zip(1..).map(|(track, i)| album_track_row(library, track, i)).collect();
    let mut contents = vec![json!({ "musicShelfRenderer": { "contents": rows } })];
    let others: Vec<_> = artist.albums().filter(|other| other.id != id).map(|other| album_card(library, other)).collect();
    if !others.is_empty() {
        let title = format!("More from {}", artist.name);
        let more = Some(browse(&artist.id));
        contents.push(Carousel { title: &title, contents: others, more, ..Default::default() }.build());
    }
    Some(two_column(&header, &section_list(contents), id))
}

pub fn artist(library: &Library, id: &str) -> Option<Value> {
    let artist = artist_by_id(id)?;
    let shuffle = artist_shuffle_id(artist);
    let mut top: Vec<_> = artist.tracks().collect();
    top.sort_by_key(|track| Reverse(track.plays));
    let similar = ARTISTS.iter().filter(|other| other.id != id && other.shares_mood(artist.moods));

    let header = json!({ "musicImmersiveHeaderRenderer": {
        "title": text(artist.name),
        "description": text(artist.bio),
        "thumbnail": thumb(id),
        "monthlyListenerCount": text(&audience(artist)),
        "playButton": button("Shuffle", shuffle_playlist(&shuffle), Some("MUSIC_SHUFFLE"), "STYLE_DARK_ON_WHITE"),
        "startRadioButton":
            button("Mix", watch_playlist(&format!("RDEM{id}")), Some("MIX"), "STYLE_DARK_ON_WHITE"),
        "subscriptionButton": { "subscribeButtonRenderer": {
            "channelId": id,
            "subscribed": library.is_subscribed(id),
            "subscriberCountText": text(artist.listeners),
            "subscribedButtonText": text("Subscribed"),
            "unsubscribedButtonText": text("Subscribe"),
            "serviceEndpoints": [
                { "subscribeEndpoint": { "channelIds": [id] } },
                { "unsubscribeEndpoint": { "channelIds": [id] } },
            ],
        } },
        "menu": artist_menu(artist),
    } });
    let page = single_column(section_list(vec![
        shelf("Top songs", top.iter().take(5).map(|track| track_row(library, track, Some(&shuffle), false))),
        carousel("Albums", artist.albums().map(|album| album_card(library, album))),
        carousel("Fans might also like", similar.map(artist_card)),
        json!({ "musicDescriptionShelfRenderer": {
            "header": text("About"), "subheader": text(&audience(artist)), "description": text(artist.bio),
        } }),
    ]));
    Some(page.with("header", Some(header)))
}
