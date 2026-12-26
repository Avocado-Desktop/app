use serde_json::{Value, json};

use super::With;
use super::atoms::{browse, bullets, cropped_thumb, link, overlay, pinned, run, runs, text, thumbnails, watch, watch_playlist};
use super::menus::{album_menu, artist_menu, playlist_menu, track_menu};
use crate::library::{LIKED_ID, Library};
use crate::seed::{Album, Artist, Playlist, Track};

pub fn length(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn artist_run(artist: &Artist) -> Value {
    link(artist.name, browse(&artist.id))
}

pub fn album_run(album: &Album) -> Value {
    link(album.title, browse(&album.id))
}

pub fn audience(artist: &Artist) -> String {
    format!("{} monthly audience", artist.listeners)
}

pub fn song_count(count: usize) -> String {
    format!("{count} song{}", if count == 1 { "" } else { "s" })
}

/// Ids for generated queues, following YouTube's prefixes.
pub fn artist_shuffle_id(artist: &Artist) -> String {
    format!("RDAO{}", artist.id)
}

pub fn radio_id(track: &Track) -> String {
    format!("RDAMVM{}", track.video_id)
}

struct Card<'a> {
    seed: &'a str,
    title: &'a str,
    subtitle: Value,
    open: Value,
    play: Option<Value>,
    circle: bool,
    pinned: bool,
    menu: Value,
}

impl Card<'_> {
    fn build(self) -> Value {
        let card = json!({
            "thumbnailRenderer": cropped_thumb(self.seed, self.circle),
            "aspectRatio": "MUSIC_TWO_ROW_ITEM_THUMBNAIL_ASPECT_RATIO_SQUARE",
            "title": runs([link(self.title, self.open.clone())]),
            "subtitle": self.subtitle,
        })
        .with("subtitleBadges", self.pinned.then(|| json!([pinned()])))
        .with("navigationEndpoint", Some(self.open))
        .with("thumbnailOverlay", self.play.map(|play| overlay(self.title, play, "BOTTOM_RIGHT")))
        .with("menu", Some(self.menu));
        json!({ "musicTwoRowItemRenderer": card })
    }
}

pub fn album_card(library: &Library, album: &Album) -> Value {
    Card {
        seed: &album.id,
        title: album.title,
        subtitle: bullets([run("Album"), artist_run(album.artist)]),
        open: browse(&album.id),
        play: Some(watch_playlist(&album.playlist_id)),
        circle: false,
        pinned: false,
        menu: album_menu(library, album),
    }
    .build()
}

pub fn playlist_card(library: &Library, playlist: &Playlist) -> Value {
    let owner = library.owner_of(&playlist.id);
    let liked = playlist.id == LIKED_ID;
    Card {
        seed: &playlist.id,
        title: &playlist.title,
        subtitle: if liked { text(owner) } else { bullets([run("Playlist"), run(owner), run(&song_count(playlist.tracks.len()))]) },
        open: browse(&format!("VL{}", playlist.id)),
        play: (!playlist.tracks.is_empty()).then(|| watch_playlist(&playlist.id)),
        circle: false,
        pinned: liked,
        menu: playlist_menu(library, playlist),
    }
    .build()
}

pub fn artist_card(artist: &Artist) -> Value {
    Card {
        seed: &artist.id,
        title: artist.name,
        subtitle: text(&audience(artist)),
        open: browse(&artist.id),
        play: None,
        circle: true,
        pinned: false,
        menu: artist_menu(artist),
    }
    .build()
}

#[derive(Default)]
struct Row<'a> {
    title: &'a str,
    /// Where the title itself leads.
    link: Option<Value>,
    columns: Vec<Value>,
    seed: Option<&'a str>,
    circle: bool,
    index: Option<usize>,
    play: Option<Value>,
    open: Option<Value>,
    duration: Option<u32>,
    video_id: Option<&'a str>,
    menu: Value,
    /// Two lines of text; without it the columns form a table.
    stacked: bool,
    tall: bool,
}

impl Row<'_> {
    fn build(self) -> Value {
        let title = runs([run(self.title).with("navigationEndpoint", self.link)]);
        let columns: Vec<_> = [title].into_iter().chain(self.columns).enumerate().map(flex_column).collect();
        let row = json!({})
            .with("thumbnail", self.seed.map(|seed| cropped_thumb(seed, self.circle)))
            .with("overlay", self.play.map(|play| overlay(self.title, play, "CENTERED")))
            .with("index", self.index.map(|index| text(&index.to_string())))
            .with("flexColumns", Some(columns.into()))
            .with("fixedColumns", self.duration.map(|seconds| json!([duration_column(seconds)])))
            .with("playlistItemData", self.video_id.map(|id| json!({ "videoId": id })))
            .with("navigationEndpoint", self.open)
            .with(
                "flexColumnDisplayStyle",
                self.stacked.then(|| "MUSIC_RESPONSIVE_LIST_ITEM_FLEX_COLUMN_DISPLAY_STYLE_TWO_LINE_STACK".into()),
            )
            .with("itemHeight", Some(format!("MUSIC_RESPONSIVE_LIST_ITEM_HEIGHT_{}", if self.tall { "TALL" } else { "MEDIUM" }).into()))
            .with("menu", Some(self.menu));
        json!({ "musicResponsiveListItemRenderer": row })
    }
}

fn flex_column((i, text): (usize, Value)) -> Value {
    let priority = if i < 2 { "HIGH" } else { "MEDIUM" };
    json!({ "musicResponsiveListItemFlexColumnRenderer": {
        "text": text,
        "displayPriority": format!("MUSIC_RESPONSIVE_LIST_ITEM_COLUMN_DISPLAY_PRIORITY_{priority}"),
    } })
}

fn duration_column(seconds: u32) -> Value {
    json!({ "musicResponsiveListItemFixedColumnRenderer": {
        "text": text(&length(seconds)),
        "displayPriority": "MUSIC_RESPONSIVE_LIST_ITEM_COLUMN_DISPLAY_PRIORITY_HIGH",
        "size": "MUSIC_RESPONSIVE_LIST_ITEM_FIXED_COLUMN_SIZE_SMALL",
    } })
}

/// `playlist_id` keeps the surrounding list as the queue; without it the server starts a radio.
pub fn track_row(library: &Library, track: &Track, playlist_id: Option<&str>, stacked: bool) -> Value {
    let play = watch(&track.video_id, playlist_id);
    Row {
        title: track.title,
        link: Some(play.clone()),
        columns: vec![runs([artist_run(track.artist)]), runs([album_run(track.album)])],
        stacked,
        seed: Some(&track.album.id),
        play: Some(play),
        duration: Some(track.seconds),
        video_id: Some(&track.video_id),
        menu: track_menu(library, track, false, playlist_id),
        ..Default::default()
    }
    .build()
}

pub fn album_track_row(library: &Library, track: &Track, index: usize) -> Value {
    let play = watch(&track.video_id, Some(&track.album.playlist_id));
    Row {
        title: track.title,
        link: Some(play.clone()),
        columns: vec![runs([artist_run(track.artist)]), text(&format!("{}M plays", track.plays))],
        stacked: true,
        index: Some(index),
        play: Some(play),
        duration: Some(track.seconds),
        video_id: Some(&track.video_id),
        menu: track_menu(library, track, false, None),
        ..Default::default()
    }
    .build()
}

pub fn song_result(library: &Library, track: &Track) -> Value {
    let play = watch(&track.video_id, None);
    let about = [run("Song"), artist_run(track.artist), album_run(track.album), run(&length(track.seconds))];
    Row {
        title: track.title,
        link: Some(play.clone()),
        columns: vec![bullets(about)],
        seed: Some(&track.album.id),
        play: Some(play),
        video_id: Some(&track.video_id),
        menu: track_menu(library, track, false, None),
        stacked: true,
        tall: true,
        ..Default::default()
    }
    .build()
}

pub fn album_result(library: &Library, album: &Album) -> Value {
    Row {
        title: album.title,
        columns: vec![bullets([run("Album"), artist_run(album.artist), run(&album.year.to_string())])],
        seed: Some(&album.id),
        play: Some(watch_playlist(&album.playlist_id)),
        open: Some(browse(&album.id)),
        menu: album_menu(library, album),
        stacked: true,
        tall: true,
        ..Default::default()
    }
    .build()
}

pub fn artist_result(artist: &Artist) -> Value {
    Row {
        title: artist.name,
        columns: vec![bullets([run("Artist"), run(&audience(artist))])],
        seed: Some(&artist.id),
        circle: true,
        open: Some(browse(&artist.id)),
        menu: artist_menu(artist),
        stacked: true,
        tall: true,
        ..Default::default()
    }
    .build()
}

pub fn playlist_result(library: &Library, playlist: &Playlist) -> Value {
    Row {
        title: &playlist.title,
        columns: vec![bullets([run("Playlist"), run(&song_count(playlist.tracks.len()))])],
        seed: Some(&playlist.id),
        play: Some(watch_playlist(&playlist.id)),
        open: Some(browse(&format!("VL{}", playlist.id))),
        menu: playlist_menu(library, playlist),
        stacked: true,
        tall: true,
        ..Default::default()
    }
    .build()
}

pub fn queue_item(library: &Library, track: &Track, playlist_id: &str, index: usize, selected: bool) -> Value {
    let byline = [artist_run(track.artist), album_run(track.album), run(&track.album.year.to_string())];
    json!({ "playlistPanelVideoRenderer": {
        "title": text(track.title),
        "longBylineText": bullets(byline),
        "shortBylineText": text(track.artist.name),
        "thumbnail": thumbnails(&track.album.id),
        "lengthText": text(&length(track.seconds)),
        "selected": selected,
        "navigationEndpoint": { "watchEndpoint": {
            "videoId": track.video_id, "playlistId": playlist_id, "index": index,
        } },
        "videoId": track.video_id,
        "menu": track_menu(library, track, true, Some(playlist_id)),
    } })
}
