use avocado_library::pages::{self, Results};
use avocado_library::strings::{fold, is_space};
use serde_json::{Value, json};

use crate::seed::{ALBUMS, ARTISTS, PLAYLISTS, TRACKS};
use crate::taste::Taste;

/// Everything that has all the words, whatever their order.
fn find(taste: &Taste, query: &str) -> Results {
    let query = fold(query);
    let words: Vec<_> = query.split(is_space).filter(|word| !word.is_empty()).collect();
    let hit = |fields: &[&str]| {
        let haystack = fold(&fields.join(" "));
        !words.is_empty() && words.iter().all(|word| haystack.contains(word))
    };
    Results {
        artists: ARTISTS.iter().filter(|artist| hit(&[&artist.name])).map(|artist| (**artist).clone()).collect(),
        albums: ALBUMS.iter().filter(|album| hit(&[&album.title, &album.artist.name])).map(|album| (**album).clone()).collect(),
        songs: TRACKS.iter().filter(|track| hit(&[&track.title, &track.artist.name])).map(|track| (**track).clone()).collect(),
        playlists: taste
            .own_playlists()
            .into_iter()
            .map(|(playlist, _)| playlist)
            .chain(PLAYLISTS.iter().map(|playlist| (**playlist).clone()))
            .filter(|playlist| hit(&[&playlist.title, &playlist.description]))
            .collect(),
    }
}

pub fn search(taste: &Taste, query: &str, params: Option<&str>) -> Value {
    pages::search(&taste.marks, &find(taste, query), query, params, "Try an artist such as Gantry or Mira Okonedo.")
}

pub fn suggestions(taste: &Taste, input: &str) -> Value {
    if fold(input).is_empty() { json!({}) } else { pages::suggestions(&taste.marks, &find(taste, input), input) }
}
