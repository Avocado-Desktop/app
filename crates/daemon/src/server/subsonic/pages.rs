//! What the server has, as pages of YouTube Music. The listener's own marks are put on them later.
use avocado_innertube::server::Body;
use avocado_library::{
    Marks, Request, Song, Target,
    build::{
        With,
        atoms::{SHUFFLE, browse, browse_with, text},
        containers::{Carousel, carousel, grid, message, section_list, single_column},
        items::{album_card, artist_card, queue_item, radio_id, track_row},
    },
    decode_token, encode_token,
    pages::{self, Portrait, Results, Tabs},
    token_field,
};
use futures::{StreamExt, stream};
use rand::seq::SliceRandom;
use serde_json::{Value, json};

use super::{
    Subsonic,
    client::{Fault, Result},
    model::{AlbumId3, ArtistId3, ArtistInfo, Child, Found, Genres, List, LyricsList, PlainLyrics},
    model::{album_of_list, album_of_page, artist_of, playlist_of},
};

const LYRICS: &str = "MPLYt_";
const RELATED: &str = "MPTRt_";
const GENRES: &str = "FEmusic_moods_and_genres";
const GENRE: &str = "FEmusic_moods_and_genres_category";
/// Albums of one row on Home.
const ROW: &str = "20";
/// Songs of a radio at a time.
const RADIO: usize = 25;
/// Requests at once, for what has to be asked for one by one.
const AT_ONCE: usize = 6;
/// Whose songs are gathered for "Shuffle" on the page of an artist.
const MOST_ALBUMS: usize = 40;
const COLORS: [u32; 6] = [0xff6f_a8dc, 0xffff_7a45, 0xff7b_c8a4, 0xff9a_7bd6, 0xfff2_c14e, 0xff5e_8c9a];

/// Songs with a name.
struct Queue {
    id: String,
    title: String,
    songs: Vec<Song>,
    radio: bool,
}

/// What the server doesn't have, or doesn't know how to say, is left out. That it can't be reached matters.
fn optional<T: Default>(found: Result<T>) -> Result<T> {
    match found {
        Err(Fault::Refused(..) | Fault::Strange) => Ok(T::default()),
        found => found,
    }
}

impl Subsonic {
    /// None: there is no such page.
    pub(super) async fn page(&self, endpoint: &str, body: &Body) -> Result<Option<Value>> {
        let request = Request(body);
        let found = match endpoint {
            "browse" => self.browse(request.text("browseId").unwrap_or_default(), request.text("params")).await,
            "search" => self.search(request.text("query").unwrap_or_default(), request.text("params")).await.map(Some),
            "music/get_search_suggestions" => match request.text("input") {
                Some(input) => self.look_for(input, 5).await.map(|found| Some(pages::suggestions(&Marks::default(), &found, input))),
                None => Ok(Some(json!({}))),
            },
            "music/get_queue" => self.queue(request).await,
            "next" => match request.text("continuation") {
                Some(token) => self.go_on(token).await,
                None => self.next(request).await,
            },
            _ => Ok(None),
        };
        match found {
            Err(fault) if fault.is_missing() => Ok(None),
            found => found,
        }
    }

    // What the server has

    async fn album(&self, id: &str) -> Result<AlbumId3> {
        self.client.get("getAlbum", "album", &[("id", id)]).await
    }
    async fn artist(&self, id: &str) -> Result<ArtistId3> {
        self.client.get("getArtist", "artist", &[("id", id)]).await
    }
    async fn info(&self, artist: &str) -> Result<ArtistInfo> {
        optional(self.client.get("getArtistInfo2", "artistInfo2", &[("id", artist), ("count", "15")]).await)
    }
    pub(super) async fn list(&self, id: &str) -> Result<List> {
        self.client.get("getPlaylist", "playlist", &[("id", id)]).await
    }
    async fn albums(&self, given: &[(&str, &str)]) -> Result<Vec<AlbumId3>> {
        Ok(optional(self.client.get::<Found>("getAlbumList2", "albumList2", given).await)?.album)
    }
    /// Any of those that list songs.
    async fn some_songs(&self, endpoint: &str, name: &str, given: &[(&str, &str)]) -> Result<Vec<Child>> {
        Ok(optional(self.client.get::<Found>(endpoint, name, given).await)?.song)
    }
    /// Those it knows, in their order.
    async fn songs(&self, ids: &[&str]) -> Result<Vec<Song>> {
        let asked = ids.iter().map(|id| async { self.client.get::<Child>("getSong", "song", &[("id", *id)]).await });
        let found: Vec<_> = stream::iter(asked.collect::<Vec<_>>()).buffered(AT_ONCE).collect().await;
        let mut songs = vec![];
        for song in found {
            match song {
                Ok(song) => songs.push(song),
                Err(Fault::Refused(..)) => {}
                Err(fault) => return Err(fault),
            }
        }
        Ok(self.model().songs(&songs))
    }
    async fn songs_by(&self, artist: &str) -> Result<(String, Vec<Song>)> {
        let ArtistId3 { name, album, .. } = self.artist(artist).await?;
        let asked: Vec<_> = album.iter().take(MOST_ALBUMS).map(|album| self.album(&album.id)).collect();
        let albums: Vec<_> = stream::iter(asked).buffered(AT_ONCE).collect().await;
        let mut songs = vec![];
        for album in albums {
            songs.extend(self.model().songs(&optional(album)?.song));
        }
        Ok((name, songs))
    }

    // Pages

    async fn browse(&self, id: &str, params: Option<&str>) -> Result<Option<Value>> {
        let marks = Marks::default();
        Ok(Some(match id {
            "FEmusic_home" => self.home().await?,
            "FEmusic_explore" => {
                let (genres, albums) = tokio::join!(self.genres(), self.albums(&[("type", "alphabeticalByName"), ("size", "60")]));
                let albums = self.model().albums(&albums?);
                let albums =
                    (!albums.is_empty()).then(|| carousel("Albums from A to Z", albums.iter().map(|album| album_card(&marks, album))));
                let sections: Vec<_> = [genres?, albums].into_iter().flatten().collect();
                single_column(section_list(if sections.is_empty() { vec![empty()] } else { sections }))
            }
            GENRES => single_column(section_list(vec![self.genres().await?.unwrap_or_else(empty)])),
            GENRE => return self.genre(params).await,
            _ if let Some(song) = id.strip_prefix(LYRICS) => return self.lyrics(song).await,
            _ if let Some(song) = id.strip_prefix(RELATED) => return self.related(song).await,
            _ if let Some(id) = album_of_page(id) => self.album_page(id).await?,
            _ if let Some(id) = artist_of(id) => self.artist_page(id).await?,
            _ if let Some(list) = id.strip_prefix("VL") => {
                if let Some(album) = album_of_list(list) {
                    return Ok(Some(self.album_page(album).await?));
                }
                let Some(id) = playlist_of(list) else { return Ok(None) };
                let list = self.list(id).await?;
                pages::playlist(&marks, &self.model().playlist(&list, false), &self.model().songs(&list.entry))
            }
            _ => return Ok(None),
        }))
    }

    async fn home(&self) -> Result<Value> {
        let row = |kind| self.albums_of(kind);
        let (new, recent, frequent, starred, random) =
            tokio::join!(row("newest"), row("recent"), row("frequent"), row("starred"), row("random"));
        let rows = [
            ("Recently added", new?),
            ("Recently played", recent?),
            ("Most played", frequent?),
            ("Your starred albums", starred?),
            ("Something else", random?),
        ];
        let marks = Marks::default();
        let rows = rows.into_iter().map(|(title, albums)| (title, self.model().albums(&albums))).filter(|(_, albums)| !albums.is_empty());
        let mut rows: Vec<_> = rows.map(|(title, albums)| carousel(title, albums.iter().map(|album| album_card(&marks, album)))).collect();
        if rows.is_empty() {
            rows.push(empty());
        }
        Ok(single_column(section_list(rows)))
    }
    async fn albums_of(&self, kind: &str) -> Result<Vec<AlbumId3>> {
        self.albums(&[("type", kind), ("size", ROW)]).await
    }

    async fn genres(&self) -> Result<Option<Value>> {
        let mut genres = optional(self.client.get::<Genres>("getGenres", "genres", &[]).await)?.genre;
        genres.retain(|genre| !genre.value.trim().is_empty() && genre.album_count + genre.song_count > 0);
        genres.sort_by(|a, b| b.song_count.cmp(&a.song_count).then_with(|| a.value.cmp(&b.value)));
        let buttons = genres.iter().zip(COLORS.iter().cycle()).map(|(genre, color)| {
            let params = encode_token(&json!({ "genre": genre.value }));
            json!({ "musicNavigationButtonRenderer": {
                "buttonText": text(&genre.value),
                "solid": { "leftStripeColor": color },
                "clickCommand": browse_with(GENRE, Some(params)),
            } })
        });
        Ok((!genres.is_empty()).then(|| grid("Genres", buttons.take(60))))
    }
    async fn genre(&self, params: Option<&str>) -> Result<Option<Value>> {
        let Some(genre) = token_field(params, "genre") else { return Ok(None) };
        let albums = [("type", "byGenre"), ("genre", genre.as_str()), ("size", "100")];
        let songs = [("genre", genre.as_str()), ("count", "50")];
        let (albums, songs) = tokio::join!(self.albums(&albums), self.some_songs("getSongsByGenre", "songsByGenre", &songs));
        let (albums, songs) = (self.model().albums(&albums?), self.model().songs(&songs?));
        let marks = Marks::default();
        let rows = songs.iter().map(|song| track_row(&marks, song, None, true)).collect();
        let songs = Carousel { title: &genre, contents: rows, per_column: Some(4), ..Carousel::default() };
        let mut sections = if songs.contents.is_empty() { vec![] } else { vec![songs.build()] };
        if !albums.is_empty() {
            sections.push(grid("Albums", albums.iter().map(|album| album_card(&marks, album))));
        }
        Ok((!sections.is_empty()).then(|| single_column(section_list(sections))))
    }

    async fn album_page(&self, id: &str) -> Result<Value> {
        let album = self.album(id).await?;
        let others = match album.artists.first().map(|artist| &artist.id).or(album.artist_id.as_ref()) {
            Some(artist) => optional(self.artist(artist).await)?.album,
            None => vec![],
        };
        let others: Vec<_> = others.into_iter().filter(|other| other.id != album.id).take(20).collect();
        let plays = |song: &Child| match song.play_count.unwrap_or_default() {
            0 => String::new(),
            1 => "1 play".into(),
            count => format!("{count} plays"),
        };
        let songs = album.song.iter().filter(|song| !song.is_video);
        let songs: Vec<_> = songs.map(|song| (self.model().song(song), plays(song))).collect();
        Ok(pages::album(&Marks::default(), &self.model().album(&album), &songs, &self.model().albums(&others)))
    }
    async fn artist_page(&self, id: &str) -> Result<Value> {
        let (artist, info) = tokio::join!(self.artist(id), self.info(id));
        let (artist, info) = (artist?, info?);
        let top = [("artist", artist.name.as_str()), ("count", "5")];
        let mut top = self.model().songs(&self.some_songs("getTopSongs", "topSongs", &top).await?);
        if top.is_empty()
            && let Some(newest) = artist.album.iter().max_by_key(|album| album.year)
        {
            // Not every server knows what is popular
            top = self.model().songs(&optional(self.album(&newest.id).await)?.song);
        }
        top.truncate(5);
        let portrait = Portrait {
            bio: plain(&info.biography.unwrap_or_default()),
            albums: self.model().albums(&artist.album),
            similar: self.model().artists(&info.similar_artist),
            artist: self.model().artist(&artist),
            top,
            subscribers: String::new(),
        };
        Ok(pages::artist(&Marks::default(), &portrait))
    }

    async fn look_for(&self, query: &str, count: usize) -> Result<Results> {
        let count = count.to_string();
        let asked = [("query", query), ("artistCount", &count), ("albumCount", &count), ("songCount", &count)];
        let found: Found = self.client.get("search3", "searchResult3", &asked).await?;
        Ok(Results {
            artists: self.model().artists(&found.artist),
            albums: self.model().albums(&found.album),
            songs: self.model().songs(&found.song),
            playlists: vec![],
        })
    }
    async fn search(&self, query: &str, params: Option<&str>) -> Result<Value> {
        let count = if pages::search_filter(params).is_some() { 100 } else { 20 };
        let (found, lists) = tokio::join!(self.look_for(query, count), self.lists());
        let mut found = found?;
        // The server can't search these
        let words: Vec<_> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let lists = optional(lists)?.into_iter().filter(|(list, _)| {
            let name = list.name.to_lowercase();
            !words.is_empty() && words.iter().all(|word| name.contains(word))
        });
        found.playlists = lists.map(|(list, own)| self.model().playlist(&list, own)).collect();
        Ok(pages::search(&Marks::default(), &found, query, params, "Try fewer words, or another spelling."))
    }

    async fn words(&self, song: &Child) -> Result<Option<Value>> {
        const SOURCE: &str = "Source: your music server";
        if self.client.has_song_lyrics().await {
            let found: LyricsList = optional(self.client.get("getLyricsBySongId", "lyricsList", &[("id", &song.id)]).await)?;
            let mut kinds: Vec<_> = found.structured_lyrics.into_iter().filter(|lyrics| !lyrics.line.is_empty()).collect();
            // The words as they are sung before translations, and those with times before others
            kinds.sort_by_key(|lyrics| (lyrics.kind.as_deref().is_some_and(|kind| kind != "main"), !lyrics.synced));
            let Some(lyrics) = kinds.into_iter().next() else { return Ok(None) };
            if !lyrics.synced {
                let words: Vec<_> = lyrics.line.iter().map(|line| line.value.as_str()).collect();
                return Ok(Some(pages::plain_lyrics(&words.join("\n"), SOURCE)));
            }
            let time = |at: Option<f64>| at.map(|at| (at - lyrics.offset).max(0.).round() as u64);
            let last = song.duration.map_or(u64::MAX >> 12, |seconds| (seconds * 1000.) as u64);
            let lines = lyrics.line.iter().enumerate().filter(|(_, line)| !line.value.trim().is_empty()).filter_map(|(at, line)| {
                let start = time(line.start)?;
                let next = lyrics.line.get(at + 1).and_then(|line| time(line.start));
                Some((start, time(line.end).or(next).unwrap_or(last).max(start), line.value.trim().to_owned()))
            });
            return Ok(Some(pages::timed_lyrics(&lines.collect::<Vec<_>>(), SOURCE)));
        }
        let about = [("artist", song.artist.as_deref().unwrap_or_default()), ("title", song.title.as_str())];
        let found: PlainLyrics = optional(self.client.get("getLyrics", "lyrics", &about).await)?;
        let words = found.value.filter(|words| !words.trim().is_empty());
        Ok(words.map(|words| pages::plain_lyrics(words.trim(), SOURCE)))
    }
    async fn lyrics(&self, song: &str) -> Result<Option<Value>> {
        let song: Child = self.client.get("getSong", "song", &[("id", song)]).await?;
        self.words(&song).await
    }

    async fn related(&self, song: &str) -> Result<Option<Value>> {
        let seed: Child = self.client.get("getSong", "song", &[("id", song)]).await?;
        let similar = self.alike(&seed).await?;
        let marks = Marks::default();
        let rows = self.model().songs(&similar);
        let rows = rows.iter().take(12).map(|song| track_row(&marks, song, Some(&radio_id(&song.video_id)), true)).collect::<Vec<_>>();
        let like = Carousel { title: "You might also like", contents: rows, per_column: Some(4), ..Carousel::default() };
        let mut sections = if like.contents.is_empty() { vec![] } else { vec![like.build()] };
        if let Some(id) = &seed.artist_id {
            let (artist, info) = tokio::join!(self.artist(id), self.info(id));
            let (artist, info) = (optional(artist)?, info?);
            let others = self.model().artists(&info.similar_artist);
            if !others.is_empty() {
                sections.push(carousel("Similar artists", others.iter().map(artist_card)));
            }
            if !artist.album.is_empty() {
                let about = self.model().artist(&artist);
                let albums = self.model().albums(&artist.album);
                let contents = albums.iter().map(|album| album_card(&marks, album)).collect();
                let more = Some(browse(&about.id));
                sections.push(Carousel { title: &about.name, contents, strapline: Some("More from"), more, ..Carousel::default() }.build());
            }
        }
        Ok((!sections.is_empty()).then(|| json!({ "contents": section_list(sections) })))
    }

    // Queues

    /// Others that go with it: what the server finds similar, then the same genre, then anything.
    async fn alike(&self, seed: &Child) -> Result<Vec<Child>> {
        let count = (2 * RADIO).to_string();
        let mut found = self.some_songs("getSimilarSongs", "similarSongs", &[("id", &seed.id), ("count", &count)]).await?;
        if found.len() < RADIO
            && let Some(genre) = seed.genre.as_deref().filter(|genre| !genre.is_empty())
        {
            found.extend(self.some_songs("getRandomSongs", "randomSongs", &[("genre", genre), ("size", &count)]).await?);
        }
        if found.len() < RADIO {
            found.extend(self.some_songs("getRandomSongs", "randomSongs", &[("size", &count)]).await?);
        }
        let mut seen = std::collections::HashSet::from([seed.id.clone()]);
        found.retain(|song| seen.insert(song.id.clone()));
        Ok(found)
    }
    /// The songs of a list by its id.
    async fn listed(&self, id: &str) -> Result<Option<(String, Vec<Song>)>> {
        Ok(Some(if let Some(artist) = id.strip_prefix("RDAO").and_then(artist_of) {
            self.songs_by(artist).await?
        } else if let Some(album) = album_of_list(id) {
            let album = self.album(album).await?;
            (album.name, self.model().songs(&album.song))
        } else if let Some(list) = playlist_of(id) {
            let list = self.list(list).await?;
            (list.name, self.model().songs(&list.entry))
        } else {
            return Ok(None);
        }))
    }
    /// What a radio starts from. The songs may be none, if the server has nothing that goes with it.
    async fn radio(&self, id: &str) -> Result<Option<(String, Vec<Song>)>> {
        let seed = if let Some(artist) = id.strip_prefix("RDEM").and_then(artist_of) {
            let about = self.artist(artist).await?;
            let similar = self.some_songs("getSimilarSongs2", "similarSongs2", &[("id", artist), ("count", "50")]).await?;
            if !similar.is_empty() {
                return Ok(Some((format!("{} Mix", about.name), self.model().songs(&similar))));
            }
            let Some(album) = about.album.first() else { return Ok(None) };
            self.album(&album.id).await?.song.into_iter().next().map(|song| song.id)
        } else if let Some(list) = id.strip_prefix("RDAMPL") {
            let Some((_, songs)) = self.listed(list).await? else { return Ok(None) };
            songs.last().map(|song| song.video_id.clone())
        } else {
            id.strip_prefix("RDAMVM").map(str::to_owned)
        };
        let Some(seed) = seed else { return Ok(None) };
        let seed: Child = self.client.get("getSong", "song", &[("id", &seed)]).await?;
        let mut songs = vec![self.model().song(&seed)];
        songs.extend(self.model().songs(&self.alike(&seed).await?));
        Ok(Some((format!("{} Mix", songs[0].title), songs)))
    }

    async fn resolve(&self, target: Target<'_>) -> Result<Option<Queue>> {
        if let Some(id) = target.playlist_id
            && let Some((title, songs)) = self.listed(id).await?
        {
            return Ok(Some(Queue { id: id.into(), title, songs, radio: false }));
        }
        let id = match (target.playlist_id.filter(|id| id.starts_with("RD")), target.video_id) {
            (Some(id), _) => id.to_owned(),
            (None, Some(song)) => radio_id(song),
            (None, None) => return Ok(None),
        };
        let Some((title, mut songs)) = self.radio(&id).await? else { return Ok(None) };
        // Begins with what was asked for, which can be another song than the radio is about
        if let Some(wanted) = target.video_id {
            match songs.iter().position(|song| song.video_id == wanted) {
                Some(at) => songs[..=at].rotate_right(1),
                None => songs.splice(..0, self.songs(&[wanted]).await?).for_each(drop),
            }
        }
        songs.truncate(RADIO);
        Ok(Some(Queue { id, title, songs, radio: true }))
    }

    async fn next(&self, request: Request<'_>) -> Result<Option<Value>> {
        let Some(Queue { id, title, mut songs, radio }) = self.resolve(request.itself()).await? else { return Ok(None) };
        if request.text("params") == Some(SHUFFLE) {
            songs.shuffle(&mut rand::rng());
        }
        let index = songs.iter().position(|song| Some(song.video_id.as_str()) == request.text("videoId")).unwrap_or(0);
        let Some(current) = songs.get(index).map(|song| song.video_id.clone()) else { return Ok(None) };
        let lyrics = match self.lyrics(&current).await {
            Err(Fault::Unreachable) => return Err(Fault::Unreachable),
            found => found.ok().flatten().map(|_| format!("{LYRICS}{current}")),
        };
        let marks = Marks::default();
        let mut contents: Vec<_> = songs.iter().enumerate().map(|(i, song)| queue_item(&marks, song, &id, i, i == index)).collect();
        if !radio {
            contents.extend(songs.last().map(pages::automix));
        }
        let panel = json!({ "playlistId": id, "isInfinite": radio, "contents": contents })
            .with("continuations", songs.last().filter(|_| radio).map(|last| more(&id, last)));
        let mut tabs = vec![pages::queue_tab(&title, panel, None)];
        tabs.extend(Tabs { lyrics, related: Some(format!("{RELATED}{current}")) }.build());
        Ok(Some(pages::page(tabs, &current, &id)))
    }
    async fn go_on(&self, token: &str) -> Result<Option<Value>> {
        let token = decode_token(token).filter(|token| token["page"] == "radio").unwrap_or_default();
        let (Some(id), Some(seed)) = (token["list"].as_str(), token["seed"].as_str()) else { return Ok(None) };
        let Some((_, songs)) = self.radio(&radio_id(seed)).await? else { return Ok(None) };
        // The first is the seed, which was in the queue already
        let mut songs = songs.into_iter().skip(1).collect::<Vec<_>>();
        songs.shuffle(&mut rand::rng());
        songs.truncate(RADIO);
        let rows = songs.iter().enumerate().map(|(i, song)| queue_item(&Marks::default(), song, id, i, false));
        let rows: Vec<_> = rows.collect();
        Ok(Some(json!({ "continuationContents": { "playlistPanelContinuation": {
            "playlistId": id, "isInfinite": true, "continuations": songs.last().map(|last| more(id, last)), "contents": rows,
        } } })))
    }
    /// Rows for "Play next", or to learn about songs.
    async fn queue(&self, request: Request<'_>) -> Result<Option<Value>> {
        let list = request.text("playlistId");
        let songs = match list {
            Some(id) => self.listed(id).await?.map(|(_, songs)| songs).unwrap_or_default(),
            None => self.songs(&request.texts("videoIds")).await?,
        };
        Ok((!songs.is_empty()).then(|| pages::queue_datas(&Marks::default(), &songs, list)))
    }
}

/// Goes on from the last song, so that it doesn't go round in circles.
fn more(list: &str, last: &Song) -> Value {
    let token = encode_token(&json!({ "page": "radio", "list": list, "seed": last.video_id }));
    json!([{ "nextRadioContinuationData": { "continuation": token } }])
}
fn empty() -> Value {
    message("There is no music on your server yet.")
}
/// Biographies come with links at their end.
fn plain(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some((before, after)) = rest.split_once('<') {
        text.push_str(before);
        let is_tag = after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match after.split_once('>').filter(|_| is_tag) {
            Some((_, after)) => rest = after,
            None => {
                text.push('<');
                rest = after;
            }
        }
    }
    text.push_str(rest);
    let text = text.replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    text.trim().trim_end_matches("Read more on Last.fm").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn biographies_lose_their_markup() {
        assert_eq!(plain("A &amp; B <a href=\"x\">Read more on Last.fm</a>"), "A & B");
        assert_eq!(plain("1 < 2 &lt; 3"), "1 < 2 < 3");
    }
}
