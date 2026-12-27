use serde_json::{Value, json};

use crate::build::With;
use crate::build::atoms::{button, shuffle_playlist, text, thumb, watch_playlist};
use crate::build::containers::{carousel, section_list, shelf, single_column};
use crate::build::items::{album_card, artist_card, artist_shuffle_id, track_row};
use crate::build::menus::{artist_menu, subscribe_endpoints};
use crate::{Album, Artist, Marks, Song};

/// About an artist. What is empty is left out.
#[derive(Debug, Default)]
pub struct Portrait {
    pub artist: Artist,
    pub bio: String,
    /// How many are subscribed: "2.1M"
    pub subscribers: String,
    pub top: Vec<Song>,
    pub albums: Vec<Album>,
    pub similar: Vec<Artist>,
}

pub fn artist(marks: &Marks, portrait: &Portrait) -> Value {
    let Portrait { artist, bio, subscribers, top, albums, similar } = portrait;
    let id = artist.id.as_str();
    let shuffle = artist_shuffle_id(artist);
    let audience = artist.audience.as_deref().unwrap_or_default();
    let header = json!({ "musicImmersiveHeaderRenderer": {
        "title": text(&artist.name),
        "description": text(bio),
        "thumbnail": thumb(&artist.cover),
        "monthlyListenerCount": text(audience),
        "playButton": button("Shuffle", shuffle_playlist(&shuffle), Some("MUSIC_SHUFFLE"), "STYLE_DARK_ON_WHITE"),
        "startRadioButton":
            button("Mix", watch_playlist(&format!("RDEM{id}")), Some("MIX"), "STYLE_DARK_ON_WHITE"),
        "subscriptionButton": { "subscribeButtonRenderer": {
            "channelId": id,
            "subscribed": marks.is_subscribed(id),
            "subscriberCountText": text(subscribers),
            "subscribedButtonText": text("Subscribed"),
            "unsubscribedButtonText": text("Subscribe"),
            "serviceEndpoints": subscribe_endpoints(id),
        } },
        "menu": artist_menu(artist),
    } });
    let sections = [
        (!top.is_empty()).then(|| shelf("Top songs", top.iter().map(|song| track_row(marks, song, Some(&shuffle), false)))),
        (!albums.is_empty()).then(|| carousel("Albums", albums.iter().map(|album| album_card(marks, album)))),
        (!similar.is_empty()).then(|| carousel("Fans might also like", similar.iter().map(artist_card))),
        (!bio.is_empty()).then(|| {
            json!({ "musicDescriptionShelfRenderer": {
                "header": text("About"), "subheader": text(audience), "description": text(bio),
            } })
        }),
    ];
    single_column(section_list(sections.into_iter().flatten().collect())).with("header", Some(header))
}
