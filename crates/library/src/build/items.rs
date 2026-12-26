use serde_json::{Value, json};

use super::With;
use super::atoms::{browse, bullets, cropped_thumb, explicit, link, overlay, pinned, run, runs, text, watch, watch_playlist};
use super::menus::{album_menu, artist_menu, playlist_menu, track_menu};
use crate::{Album, Artist, Link, Marks, Playlist, PlaylistKind, Song};

pub fn length(seconds: u32) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

pub fn link_run(to: &Link) -> Value {
    match &to.id {
        Some(id) => link(&to.name, browse(id)),
        None => run(&to.name),
    }
}

/// The names, with commas between them.
pub fn artist_runs(artists: &[Link]) -> Vec<Value> {
    let runs = artists.iter().enumerate().flat_map(|(i, artist)| [(i > 0).then(|| run(", ")), Some(link_run(artist))]);
    runs.flatten().collect()
}

/// Groups of runs, with bullets between those that have any.
fn byline(groups: impl IntoIterator<Item = Vec<Value>>) -> Value {
    let groups = groups.into_iter().filter(|group| !group.is_empty()).enumerate();
    runs(groups.flat_map(|(i, group)| (i > 0).then(|| run(" • ")).into_iter().chain(group)))
}

pub fn names(artists: &[Link]) -> String {
    artists.iter().map(|artist| artist.name.as_str()).collect::<Vec<_>>().join(", ")
}

pub fn song_count(count: usize) -> String {
    format!("{count} song{}", if count == 1 { "" } else { "s" })
}

/// Ids for generated queues, following YouTube's prefixes.
pub fn artist_shuffle_id(artist: &Artist) -> String {
    format!("RDAO{}", artist.id)
}

pub fn radio_id(video_id: &str) -> String {
    format!("RDAMVM{video_id}")
}

struct Card<'a> {
    cover: &'a Value,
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
            "thumbnailRenderer": cropped_thumb(self.cover, self.circle),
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

pub fn album_card(marks: &Marks, album: &Album) -> Value {
    Card {
        cover: &album.cover,
        title: &album.title,
        subtitle: byline([vec![run("Album")], artist_runs(&album.artists)]),
        open: browse(&album.id),
        play: Some(watch_playlist(&album.playlist_id)),
        circle: false,
        pinned: false,
        menu: album_menu(marks, album),
    }
    .build()
}

pub fn playlist_card(marks: &Marks, playlist: &Playlist) -> Value {
    let liked = playlist.kind == PlaylistKind::Liked;
    let about =
        [Some("Playlist".to_owned()), Some(playlist.owner.clone()).filter(|owner| !owner.is_empty()), playlist.count.map(song_count)];
    Card {
        cover: &playlist.cover,
        title: &playlist.title,
        subtitle: if liked { text(&playlist.owner) } else { bullets(about.iter().flatten().map(|part| run(part))) },
        open: browse(&format!("VL{}", playlist.id)),
        play: (!playlist.is_empty()).then(|| watch_playlist(&playlist.id)),
        circle: false,
        pinned: liked,
        menu: playlist_menu(marks, playlist),
    }
    .build()
}

pub fn artist_card(artist: &Artist) -> Value {
    Card {
        cover: &artist.cover,
        title: &artist.name,
        subtitle: text(artist.audience.as_deref().unwrap_or("Artist")),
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
    cover: Option<&'a Value>,
    circle: bool,
    index: Option<usize>,
    play: Option<Value>,
    open: Option<Value>,
    duration: Option<u32>,
    video_id: Option<&'a str>,
    explicit: bool,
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
            .with("thumbnail", self.cover.map(|cover| cropped_thumb(cover, self.circle)))
            .with("overlay", self.play.map(|play| overlay(self.title, play, "CENTERED")))
            .with("index", self.index.map(|index| text(&index.to_string())))
            .with("flexColumns", Some(columns.into()))
            .with("fixedColumns", self.duration.map(|seconds| json!([duration_column(seconds)])))
            .with("badges", self.explicit.then(|| json!([explicit()])))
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
pub fn track_row(marks: &Marks, song: &Song, playlist_id: Option<&str>, stacked: bool) -> Value {
    let play = watch(&song.video_id, playlist_id);
    Row {
        title: &song.title,
        link: Some(play.clone()),
        columns: vec![runs(artist_runs(&song.artists)), runs(song.album.iter().map(link_run))],
        stacked,
        cover: Some(&song.cover),
        play: Some(play),
        duration: song.seconds,
        video_id: Some(&song.video_id),
        explicit: song.explicit,
        menu: track_menu(marks, song, false, playlist_id),
        ..Default::default()
    }
    .build()
}

/// `playlist_id`: of the album. `plays`: "45M plays"
pub fn album_track_row(marks: &Marks, song: &Song, playlist_id: &str, plays: &str, index: usize) -> Value {
    let play = watch(&song.video_id, Some(playlist_id));
    Row {
        title: &song.title,
        link: Some(play.clone()),
        columns: vec![runs(artist_runs(&song.artists)), text(plays)],
        stacked: true,
        index: Some(index),
        play: Some(play),
        duration: song.seconds,
        video_id: Some(&song.video_id),
        explicit: song.explicit,
        menu: track_menu(marks, song, false, None),
        ..Default::default()
    }
    .build()
}

pub fn song_result(marks: &Marks, song: &Song) -> Value {
    let play = watch(&song.video_id, None);
    let about = [
        vec![run("Song")],
        artist_runs(&song.artists),
        song.album.iter().map(link_run).collect(),
        song.seconds.iter().map(|&seconds| run(&length(seconds))).collect(),
    ];
    Row {
        title: &song.title,
        link: Some(play.clone()),
        columns: vec![byline(about)],
        cover: Some(&song.cover),
        play: Some(play),
        video_id: Some(&song.video_id),
        explicit: song.explicit,
        menu: track_menu(marks, song, false, None),
        stacked: true,
        tall: true,
        ..Default::default()
    }
    .build()
}

pub fn album_result(marks: &Marks, album: &Album) -> Value {
    Row {
        title: &album.title,
        columns: vec![byline([vec![run("Album")], artist_runs(&album.artists), album.year.iter().map(|year| run(year)).collect()])],
        cover: Some(&album.cover),
        play: Some(watch_playlist(&album.playlist_id)),
        open: Some(browse(&album.id)),
        menu: album_menu(marks, album),
        stacked: true,
        tall: true,
        ..Default::default()
    }
    .build()
}

pub fn artist_result(artist: &Artist) -> Value {
    Row {
        title: &artist.name,
        columns: vec![bullets(["Artist"].into_iter().chain(artist.audience.as_deref()).map(run))],
        cover: Some(&artist.cover),
        circle: true,
        open: Some(browse(&artist.id)),
        menu: artist_menu(artist),
        stacked: true,
        tall: true,
        ..Default::default()
    }
    .build()
}

pub fn playlist_result(marks: &Marks, playlist: &Playlist) -> Value {
    let count = playlist.count.map(song_count);
    Row {
        title: &playlist.title,
        columns: vec![bullets(["Playlist"].into_iter().chain(count.as_deref()).map(run))],
        cover: Some(&playlist.cover),
        play: Some(watch_playlist(&playlist.id)),
        open: Some(browse(&format!("VL{}", playlist.id))),
        menu: playlist_menu(marks, playlist),
        stacked: true,
        tall: true,
        ..Default::default()
    }
    .build()
}

pub fn queue_item(marks: &Marks, song: &Song, playlist_id: &str, index: usize, selected: bool) -> Value {
    let about =
        [artist_runs(&song.artists), song.album.iter().map(link_run).collect(), song.year.iter().map(|year| run(year)).collect::<Vec<_>>()];
    let item = json!({
        "title": text(&song.title),
        "longBylineText": byline(about),
        "shortBylineText": text(&names(&song.artists)),
        "thumbnail": song.cover,
    })
    .with("lengthText", song.seconds.map(|seconds| text(&length(seconds))))
    .with("badges", song.explicit.then(|| json!([explicit()])))
    .with("selected", Some(selected.into()))
    .with("navigationEndpoint", Some(json!({ "watchEndpoint": { "videoId": song.video_id, "playlistId": playlist_id, "index": index } })))
    .with("videoId", Some(song.video_id.as_str().into()))
    .with("menu", Some(track_menu(marks, song, true, Some(playlist_id))));
    json!({ "playlistPanelVideoRenderer": item })
}
