use std::cmp::Reverse;

use avocado_library::Song;
use avocado_library::build::With;
use avocado_library::build::atoms::{browse, bullets, button, play_button, run, runs, shuffle_playlist, text, thumb, watch_playlist};
use avocado_library::build::containers::{Carousel, carousel, section_list, shelf, single_column};
use avocado_library::build::items::{album_card, album_track_row, artist_card, artist_runs, artist_shuffle_id, track_row};
use avocado_library::build::menus::{album_menu, artist_menu, save_toggle};
use avocado_library::pages::{self, header_page, size};
use serde_json::{Value, json};

use crate::seed::{ARTISTS, album_by_id, artist_by_id};
use crate::taste::Taste;

pub fn playlist(taste: &Taste, id: &str) -> Option<Value> {
    let (playlist, tracks) = taste.playlist(id)?;
    let songs: Vec<Song> = tracks.into_iter().map(|track| (**track).clone()).collect();
    Some(pages::playlist(&taste.marks, &playlist, &songs))
}

pub fn album(taste: &Taste, id: &str) -> Option<Value> {
    let album = album_by_id(id)?;
    let artist = album.artist;
    let header = json!({
        "thumbnail": thumb(&album.cover),
        "title": text(&album.title),
        "subtitle": bullets([run("Album"), run(&album.year.to_string())]),
        "straplineTextOne": runs(artist_runs(&album.artists)),
        "secondSubtitle": size(album.tracks().iter().map(|track| &**track)),
        "buttons": [
            save_toggle(&taste.marks, &album.playlist_id),
            play_button(&album.title, watch_playlist(&album.playlist_id)),
            album_menu(&taste.marks, album),
        ],
    });
    let rows: Vec<_> = album
        .tracks()
        .iter()
        .zip(1..)
        .map(|(track, i)| album_track_row(&taste.marks, track, &album.playlist_id, &format!("{}M plays", track.plays), i))
        .collect();
    let mut contents = vec![json!({ "musicShelfRenderer": { "contents": rows } })];
    let others: Vec<_> = artist.albums().filter(|other| other.id != id).map(|other| album_card(&taste.marks, other)).collect();
    if !others.is_empty() {
        let title = format!("More from {}", artist.name);
        let more = Some(browse(&artist.id));
        contents.push(Carousel { title: &title, contents: others, more, ..Default::default() }.build());
    }
    Some(header_page(&header, &section_list(contents), &album.cover))
}

pub fn artist(taste: &Taste, id: &str) -> Option<Value> {
    let artist = artist_by_id(id)?;
    let shuffle = artist_shuffle_id(artist);
    let audience = artist.audience.as_deref().unwrap_or_default();
    let mut top: Vec<_> = artist.tracks().collect();
    top.sort_by_key(|track| Reverse(track.plays));
    let similar = ARTISTS.iter().filter(|other| other.id != id && other.shares_mood(artist.moods));

    let header = json!({ "musicImmersiveHeaderRenderer": {
        "title": text(&artist.name),
        "description": text(artist.bio),
        "thumbnail": thumb(&artist.cover),
        "monthlyListenerCount": text(audience),
        "playButton": button("Shuffle", shuffle_playlist(&shuffle), Some("MUSIC_SHUFFLE"), "STYLE_DARK_ON_WHITE"),
        "startRadioButton":
            button("Mix", watch_playlist(&format!("RDEM{id}")), Some("MIX"), "STYLE_DARK_ON_WHITE"),
        "subscriptionButton": { "subscribeButtonRenderer": {
            "channelId": id,
            "subscribed": taste.marks.is_subscribed(id),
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
        shelf("Top songs", top.iter().take(5).map(|track| track_row(&taste.marks, track, Some(&shuffle), false))),
        carousel("Albums", artist.albums().map(|album| album_card(&taste.marks, album))),
        carousel("Fans might also like", similar.map(|artist| artist_card(artist))),
        json!({ "musicDescriptionShelfRenderer": {
            "header": text("About"), "subheader": text(audience), "description": text(artist.bio),
        } }),
    ]));
    Some(page.with("header", Some(header)))
}
