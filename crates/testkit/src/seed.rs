//! The music of the service, all invented.

use std::collections::HashMap;
use std::ops::{Deref, Range};
use std::sync::LazyLock;

use avocado_library::strings::{base36, hash, without_marks};
use avocado_library::{self as library, Link, drawn};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Focus,
    Energize,
    Relax,
    Night,
    Commute,
    Rain,
}

impl Mood {
    pub const ALL: [Self; 6] = [Self::Focus, Self::Energize, Self::Relax, Self::Night, Self::Commute, Self::Rain];

    /// How the mood is written in tokens.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Focus => "focus",
            Self::Energize => "energize",
            Self::Relax => "relax",
            Self::Night => "night",
            Self::Commute => "commute",
            Self::Rain => "rain",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mood| mood.key() == key)
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Focus => "Focus",
            Self::Energize => "Energize",
            Self::Relax => "Relax",
            Self::Night => "Late night",
            Self::Commute => "Commute",
            Self::Rain => "Rainy day",
        }
    }

    /// ARGB, as the real format sends it.
    pub const fn color(self) -> u32 {
        match self {
            Self::Focus => 0xff6f_a8dc,
            Self::Energize => 0xffff_7a45,
            Self::Relax => 0xff7b_c8a4,
            Self::Night => 0xff9a_7bd6,
            Self::Commute => 0xfff2_c14e,
            Self::Rain => 0xff5e_8c9a,
        }
    }
}

pub struct Artist {
    /// As pages show it.
    shown: library::Artist,
    pub bio: &'static str,
    /// "5.8M"
    pub listeners: &'static str,
    pub moods: &'static [Mood],
}

impl Artist {
    pub fn albums(&self) -> impl Iterator<Item = &'static Album> {
        ALBUMS.iter().filter(|album| album.artist.id == self.id)
    }

    pub fn tracks(&self) -> impl Iterator<Item = &'static Track> {
        TRACKS.iter().filter(|track| track.artist.id == self.id)
    }

    pub fn shares_mood(&self, moods: &[Mood]) -> bool {
        self.moods.iter().any(|mood| moods.contains(mood))
    }
}

pub struct Album {
    shown: library::Album,
    pub year: u16,
    pub artist: &'static Artist,
    /// Where the album's songs are in `TRACKS`.
    range: Range<usize>,
}

impl Album {
    pub fn tracks(&self) -> &'static [Track] {
        &TRACKS[self.range.clone()]
    }
}

pub struct Track {
    shown: library::Song,
    pub seconds: u32,
    /// In millions.
    pub plays: u32,
    pub artist: &'static Artist,
}

pub struct Playlist {
    shown: library::Playlist,
    pub moods: &'static [Mood],
    pub tracks: Vec<&'static Track>,
}

impl Deref for Artist {
    type Target = library::Artist;
    fn deref(&self) -> &library::Artist {
        &self.shown
    }
}
impl Deref for Album {
    type Target = library::Album;
    fn deref(&self) -> &library::Album {
        &self.shown
    }
}
impl Deref for Track {
    type Target = library::Song;
    fn deref(&self) -> &library::Song {
        &self.shown
    }
}
impl Deref for Playlist {
    type Target = library::Playlist;
    fn deref(&self) -> &library::Playlist {
        &self.shown
    }
}

struct ArtistSeed {
    name: &'static str,
    listeners: &'static str,
    moods: &'static [Mood],
    bio: &'static str,
    albums: &'static [AlbumSeed],
}

struct AlbumSeed {
    title: &'static str,
    year: u16,
    /// Title and length.
    tracks: &'static [(&'static str, &'static str)],
}

const SEED: &[ArtistSeed] = &[
    ArtistSeed {
        name: "The Night Porters",
        listeners: "2.1M",
        moods: &[Mood::Night, Mood::Rain],
        bio: "Four former hotel staff from Leith who write songs about guests they never met. Recorded mostly between 1 and 5 a.m.",
        albums: &[
            AlbumSeed {
                title: "Lobby Music",
                year: 2024,
                tracks: &[
                    ("Key Card", "3:42"),
                    ("Service Lift", "4:05"),
                    ("Room 309 Again", "2:58"),
                    ("Do Not Disturb", "5:11"),
                    ("Late Checkout", "4:27"),
                ],
            },
            AlbumSeed {
                title: "Continental",
                year: 2021,
                tracks: &[("Bread Roll", "2:31"), ("Tiny Jam", "3:03"), ("Wake-Up Call", "3:49"), ("Left Luggage", "4:40")],
            },
        ],
    },
    ArtistSeed {
        name: "Mira Okonedo",
        listeners: "5.8M",
        moods: &[Mood::Relax, Mood::Night],
        bio: "Singer and harpist. Her second record was written on a borrowed instrument that was missing six strings.",
        albums: &[
            AlbumSeed {
                title: "Six Strings Short",
                year: 2025,
                tracks: &[
                    ("Borrowed", "3:16"),
                    ("Hollow Tuning", "4:22"),
                    ("Salt on the Sill", "3:38"),
                    ("Aunt Ada", "2:47"),
                    ("Give It Back", "5:02"),
                ],
            },
            AlbumSeed {
                title: "Warm Side of the Glass",
                year: 2022,
                tracks: &[("Condensation", "3:29"), ("Kettle", "2:55"), ("Your Coat, My Chair", "4:13"), ("Porch Light", "3:51")],
            },
        ],
    },
    ArtistSeed {
        name: "Gantry",
        listeners: "940K",
        moods: &[Mood::Energize, Mood::Commute],
        bio: "Dockside techno duo. Every kick drum on their records is a real shipping container.",
        albums: &[
            AlbumSeed {
                title: "Forty-Foot High Cube",
                year: 2025,
                tracks: &[("Twistlock", "6:12"), ("Reach Stacker", "5:44"), ("Lashing Rod", "7:01"), ("Bay 14", "5:20")],
            },
            AlbumSeed {
                title: "Tare Weight",
                year: 2023,
                tracks: &[("Demurrage", "6:33"), ("Bill of Lading", "4:58"), ("Slack Tide", "7:26"), ("Bonded Store", "5:39")],
            },
        ],
    },
    ArtistSeed {
        name: "Paper Weather",
        listeners: "3.3M",
        moods: &[Mood::Rain, Mood::Focus],
        bio: "Ambient project built from barograph readings and a slightly broken upright piano.",
        albums: &[
            AlbumSeed {
                title: "Isobars",
                year: 2024,
                tracks: &[("1013", "5:55"), ("Falling Slowly", "6:40"), ("Occluded Front", "7:18"), ("Trace", "4:09")],
            },
            AlbumSeed {
                title: "Small Craft Advisory",
                year: 2020,
                tracks: &[("Viking, North Utsire", "4:44"), ("Good, Occasionally Poor", "5:31"), ("Veering Four", "6:06")],
            },
        ],
    },
    ArtistSeed {
        name: "Lucía Ferrán",
        listeners: "7.4M",
        moods: &[Mood::Energize, Mood::Commute],
        bio: "Pop songwriter from Valencia with a background in competitive table tennis. The backing claps are real rallies.",
        albums: &[
            AlbumSeed {
                title: "Match Point",
                year: 2025,
                tracks: &[
                    ("Topspin", "2:49"),
                    ("Deuce", "3:07"),
                    ("Net Cord", "2:36"),
                    ("Doble Falta", "3:21"),
                    ("Cambio de Lado", "3:58"),
                ],
            },
            AlbumSeed {
                title: "Verano en Bucle",
                year: 2023,
                tracks: &[("Persiana", "3:02"), ("Horchata", "2:44"), ("Siesta Rota", "3:33"), ("Última Playa", "4:10")],
            },
        ],
    },
    ArtistSeed {
        name: "Desk Fan Orchestra",
        listeners: "610K",
        moods: &[Mood::Focus, Mood::Relax],
        bio: "Eleven players, eleven fans, one extension lead. Instrumental music for getting things done in warm rooms.",
        albums: &[
            AlbumSeed {
                title: "Oscillate",
                year: 2024,
                tracks: &[("Speed One", "4:16"), ("Speed Two", "4:16"), ("Speed Three", "4:16"), ("Paperweights Required", "5:48")],
            },
            AlbumSeed {
                title: "Extension Lead",
                year: 2022,
                tracks: &[("Daisy Chain", "3:57"), ("Not to Code", "4:31"), ("Fuse Box Waltz", "3:12")],
            },
        ],
    },
    ArtistSeed {
        name: "Cold Brew Cassette",
        listeners: "1.7M",
        moods: &[Mood::Focus, Mood::Commute, Mood::Rain],
        bio: "Beats dubbed to tape, left in a fridge overnight, and played back.",
        albums: &[
            AlbumSeed {
                title: "Side B Only",
                year: 2025,
                tracks: &[
                    ("Steep", "2:12"),
                    ("Coarse Grind", "1:58"),
                    ("Fridge Hum", "2:25"),
                    ("Paper Filter", "2:07"),
                    ("Twelve Hours", "3:00"),
                ],
            },
            AlbumSeed {
                title: "Loyalty Card",
                year: 2023,
                tracks: &[("Nine Stamps", "2:19"), ("Tenth One Free", "2:33"), ("Oat", "1:46")],
            },
        ],
    },
    ArtistSeed {
        name: "Harrow & Vane",
        listeners: "1.2M",
        moods: &[Mood::Relax, Mood::Rain],
        bio: "Folk duo and part-time weathercock restorers. Tour exclusively by towns with working spires.",
        albums: &[
            AlbumSeed {
                title: "Spire Season",
                year: 2024,
                tracks: &[("Gilt and Copper", "3:44"), ("Due West", "4:18"), ("Ladder Song", "2:59"), ("The Rooster at St Anne’s", "5:06")],
            },
            AlbumSeed {
                title: "Field Repairs",
                year: 2021,
                tracks: &[("Baler Twine", "3:26"), ("Gatepost", "3:41"), ("Long Acre", "4:52")],
            },
        ],
    },
];

fn slug(name: &str) -> String {
    without_marks(name).filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

fn parse_length(length: &str) -> u32 {
    length.split(':').fold(0, |total, part| total * 60 + part.parse::<u32>().expect("lengths in the seed are numbers"))
}

/// YouTube video ids are 11 characters from the base64url alphabet.
fn video_id(name: &str) -> String {
    let mut id = base36(hash(name).into()) + &base36(hash(&format!("{name}#")).into());
    id.truncate(11);
    format!("{id:0<11}")
}

pub static ARTISTS: LazyLock<Vec<Artist>> = LazyLock::new(|| {
    SEED.iter()
        .map(|seed| Artist {
            shown: {
                let id = format!("UC{}", slug(seed.name));
                let audience = Some(format!("{} monthly audience", seed.listeners));
                library::Artist { cover: drawn(&id), id, name: seed.name.into(), audience }
            },
            bio: seed.bio,
            listeners: seed.listeners,
            moods: seed.moods,
        })
        .collect()
});

pub static ALBUMS: LazyLock<Vec<Album>> = LazyLock::new(|| {
    let mut start = 0;
    SEED.iter()
        .zip(ARTISTS.iter())
        .flat_map(|(seed, artist)| seed.albums.iter().map(move |album| (album, artist)))
        .map(|(album, artist)| {
            let key = slug(album.title);
            let range = start..start + album.tracks.len();
            start = range.end;
            let id = format!("MPREb_{key}");
            let shown = library::Album {
                cover: drawn(&id),
                id,
                playlist_id: format!("OLAK5uy_{key}"),
                title: album.title.into(),
                year: Some(album.year.to_string()),
                artists: vec![Link::new(&artist.name, &artist.id)],
            };
            Album { shown, year: album.year, artist, range }
        })
        .collect()
});

pub static TRACKS: LazyLock<Vec<Track>> = LazyLock::new(|| {
    SEED.iter()
        .flat_map(|seed| seed.albums)
        .zip(ALBUMS.iter())
        .flat_map(|(seed, album)| seed.tracks.iter().map(move |track| (track, album)))
        .map(|(&(title, length), album)| {
            let video_id = video_id(&format!("{}/{title}", slug(&album.title)));
            let (seconds, plays) = (parse_length(length), 1 + hash(&video_id) % 480);
            let shown = library::Song {
                video_id,
                title: title.into(),
                seconds: Some(seconds),
                artists: album.artists.clone(),
                album: Some(Link::new(&album.title, &album.id)),
                year: album.shown.year.clone(),
                cover: album.cover.clone(),
                explicit: false,
            };
            Track { shown, seconds, plays, artist: album.artist }
        })
        .collect()
});

/// Picks every track by artists with one of the moods, interleaved so neighbours differ.
fn mix(moods: &[Mood], count: usize) -> Vec<&'static Track> {
    let salt = moods.iter().map(|mood| mood.key()).collect::<Vec<_>>().join(",");
    let mut tracks: Vec<_> = TRACKS.iter().filter(|track| track.artist.shares_mood(moods)).collect();
    tracks.sort_by_key(|track| hash(&format!("{salt}{}", track.video_id)));
    tracks.truncate(count);
    tracks
}

fn playlist(title: &str, description: &str, moods: &'static [Mood], count: usize) -> Playlist {
    let (id, tracks) = (format!("PL{}", slug(title)), mix(moods, count));
    let shown = library::Playlist {
        cover: drawn(&id),
        id,
        title: title.into(),
        description: description.into(),
        owner: "Avocado".into(),
        count: Some(tracks.len()),
        shared: true,
        ..Default::default()
    };
    Playlist { shown, moods, tracks }
}

#[rustfmt::skip]
pub static PLAYLISTS: LazyLock<Vec<Playlist>> = LazyLock::new(|| {
    use Mood::{Commute, Energize, Focus, Night, Rain, Relax};
    vec![
        playlist("Inbox Zero", "Nothing with words. Nothing that builds. Just enough motion to keep you typing.", &[Focus], 16),
        playlist("Last Train Home", "For the 00:14 and everyone asleep on it.", &[Night, Commute], 18),
        playlist("Rain Delay", "Play is suspended. Pavilion music while the covers are on.", &[Rain], 15),
        playlist("Leg Day", "Shipping containers and table tennis, at 128 beats per minute.", &[Energize], 14),
        playlist("Slow Sunday", "Two coffees in, no plans.", &[Relax], 16),
        playlist("Platform 9", "Get there without remembering the journey.", &[Commute], 14),
        playlist("Lamp On, Phone Off", "Quiet voices for the end of the day.", &[Night, Relax], 17),
        playlist("Deep Work, Shallow Sea", "Drifting instrumentals, pressure falling slowly.", &[Focus, Rain], 20),
    ]
});

type Index<T> = LazyLock<HashMap<&'static str, &'static T>>;

static ARTIST_BY_ID: Index<Artist> = LazyLock::new(|| ARTISTS.iter().map(|a| (a.id.as_str(), a)).collect());
static ALBUM_BY_ID: Index<Album> = LazyLock::new(|| ALBUMS.iter().map(|a| (a.id.as_str(), a)).collect());
static ALBUM_BY_PLAYLIST_ID: Index<Album> = LazyLock::new(|| ALBUMS.iter().map(|a| (a.playlist_id.as_str(), a)).collect());
static PLAYLIST_BY_ID: Index<Playlist> = LazyLock::new(|| PLAYLISTS.iter().map(|p| (p.id.as_str(), p)).collect());
static TRACK_BY_ID: Index<Track> = LazyLock::new(|| TRACKS.iter().map(|t| (t.video_id.as_str(), t)).collect());

pub fn artist_by_id(id: &str) -> Option<&'static Artist> {
    ARTIST_BY_ID.get(id).copied()
}
pub fn album_by_id(id: &str) -> Option<&'static Album> {
    ALBUM_BY_ID.get(id).copied()
}
pub fn album_by_playlist_id(id: &str) -> Option<&'static Album> {
    ALBUM_BY_PLAYLIST_ID.get(id).copied()
}
pub fn playlist_by_id(id: &str) -> Option<&'static Playlist> {
    PLAYLIST_BY_ID.get(id).copied()
}
pub fn track_by_id(video_id: &str) -> Option<&'static Track> {
    TRACK_BY_ID.get(video_id).copied()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::lyrics::{LYRICS, lyrics};

    #[test]
    fn ids_are_unique() {
        assert_eq!(TRACK_BY_ID.len(), TRACKS.len());
        assert_eq!(ALBUM_BY_ID.len(), ALBUMS.len());
        assert_eq!(ARTIST_BY_ID.len(), ARTISTS.len());
        assert_eq!(PLAYLIST_BY_ID.len(), PLAYLISTS.len());
    }

    #[test]
    fn every_vocal_track_has_lyrics_and_every_lyric_has_a_track() {
        let titles: HashSet<_> = TRACKS.iter().map(|track| track.title.as_str()).collect();
        let orphans: Vec<_> = LYRICS.iter().filter(|(title, _)| !titles.contains(title)).collect();
        assert!(orphans.is_empty(), "{orphans:?}");
        let vocal = ["The Night Porters", "Mira Okonedo", "Lucía Ferrán", "Harrow & Vane"];
        let silent: Vec<_> = TRACKS
            .iter()
            .filter(|track| vocal.contains(&track.artist.name.as_str()) && lyrics(&track.title).is_none())
            .map(|track| &track.title)
            .collect();
        assert!(silent.is_empty(), "{silent:?}");
    }
}
