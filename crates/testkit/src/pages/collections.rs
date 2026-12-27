use std::cmp::Reverse;

use avocado_library::Song;
use avocado_library::pages::{self, Portrait};
use serde_json::Value;

use crate::seed::{ARTISTS, album_by_id, artist_by_id};
use crate::taste::Taste;

pub fn playlist(taste: &Taste, id: &str) -> Option<Value> {
    let (playlist, tracks) = taste.playlist(id)?;
    let songs: Vec<Song> = tracks.into_iter().map(|track| (**track).clone()).collect();
    Some(pages::playlist(&taste.marks, &playlist, &songs))
}

pub fn album(taste: &Taste, id: &str) -> Option<Value> {
    let album = album_by_id(id)?;
    let songs: Vec<_> = album.tracks().iter().map(|track| ((**track).clone(), format!("{}M plays", track.plays))).collect();
    let others: Vec<_> = album.artist.albums().filter(|other| other.id != id).map(|other| (**other).clone()).collect();
    Some(pages::album(&taste.marks, album, &songs, &others))
}

pub fn artist(taste: &Taste, id: &str) -> Option<Value> {
    let artist = artist_by_id(id)?;
    let mut top: Vec<_> = artist.tracks().collect();
    top.sort_by_key(|track| Reverse(track.plays));
    let similar = ARTISTS.iter().filter(|other| other.id != id && other.shares_mood(artist.moods));
    let portrait = Portrait {
        artist: (**artist).clone(),
        bio: artist.bio.into(),
        subscribers: artist.listeners.into(),
        top: top.into_iter().take(5).map(|track| (**track).clone()).collect(),
        albums: artist.albums().map(|album| (**album).clone()).collect(),
        similar: similar.map(|artist| (**artist).clone()).collect(),
    };
    Some(pages::artist(&taste.marks, &portrait))
}
