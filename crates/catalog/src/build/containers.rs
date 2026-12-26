use serde_json::{Value, json};

use super::With;
use super::atoms::{browse_with, button, link, run, runs, text};
use crate::seed::Mood;
use crate::token::encode_token;

#[derive(Default)]
pub struct Carousel<'a> {
    pub title: &'a str,
    pub contents: Vec<Value>,
    pub strapline: Option<&'a str>,
    /// Where the title and a "More" button lead.
    pub more: Option<Value>,
    pub per_column: Option<usize>,
}

impl Carousel<'_> {
    pub fn build(self) -> Value {
        let title = match &self.more {
            Some(more) => link(self.title, more.clone()),
            None => run(self.title),
        };
        let header = json!({ "title": runs([title]) })
            .with("strapline", self.strapline.map(text))
            .with("headerStyle", Some("MUSIC_CAROUSEL_SHELF_BASIC_HEADER_STYLE_DEFAULT".into()))
            .with("moreContentButton", self.more.map(|more| button("More", more, None, "STYLE_TEXT")));
        let shelf = json!({
            "header": { "musicCarouselShelfBasicHeaderRenderer": header },
            "contents": self.contents,
            "itemSize": "COLLECTION_STYLE_ITEM_SIZE_MEDIUM",
        })
        .with("numItemsPerColumn", self.per_column.map(|rows| rows.to_string().into()));
        json!({ "musicCarouselShelfRenderer": shelf })
    }
}

/// A carousel with nothing but a title.
pub fn carousel(title: &str, contents: impl IntoIterator<Item = Value>) -> Value {
    Carousel { title, contents: contents.into_iter().collect(), ..Default::default() }.build()
}

pub fn shelf(title: &str, contents: impl IntoIterator<Item = Value>) -> Value {
    json!({ "musicShelfRenderer": { "title": text(title), "contents": contents.into_iter().collect::<Vec<_>>() } })
}

/// A shelf that ends in a link, such as "Show all".
pub fn shelf_with_more(title: &str, contents: &[Value], more: &str, endpoint: Value) -> Value {
    json!({ "musicShelfRenderer": {
        "title": text(title), "contents": contents, "bottomText": text(more), "bottomEndpoint": endpoint,
    } })
}

pub fn grid(title: &str, items: impl IntoIterator<Item = Value>) -> Value {
    json!({ "gridRenderer": {
        "header": { "gridHeaderRenderer": { "title": text(title) } },
        "items": items.into_iter().collect::<Vec<_>>(),
    } })
}

pub fn message(value: &str) -> Value {
    json!({ "itemSectionRenderer": { "contents": [{ "messageRenderer": { "text": text(value) } }] } })
}

pub fn mood_button(mood: Mood) -> Value {
    let params = encode_token(&json!({ "mood": mood.key() }));
    json!({ "musicNavigationButtonRenderer": {
        "buttonText": text(mood.title()),
        "solid": { "leftStripeColor": mood.color() },
        "clickCommand": browse_with("FEmusic_moods_and_genres_category", Some(params)),
    } })
}

/// A filter that can be switched on and off.
pub fn chip(title: &str, selected: bool, select: Value, deselect: Value) -> Value {
    json!({ "chipCloudChipRenderer": {
        "style": { "styleType": "STYLE_LARGE_TRANSLUCENT_AND_SELECTED_WHITE" },
        "text": text(title),
        "isSelected": selected,
        "navigationEndpoint": select,
        "onDeselectedCommand": deselect,
    } })
}

pub fn chips(chips: impl IntoIterator<Item = Value>) -> Value {
    json!({ "chipCloudRenderer": { "chips": chips.into_iter().collect::<Vec<_>>(), "horizontalScrollable": true } })
}

pub fn continuations(token: &Value) -> Value {
    json!([{ "nextContinuationData": { "continuation": encode_token(token) } }])
}

pub fn section_list(contents: Vec<Value>) -> Value {
    section_list_with(contents, None, None)
}

/// `next` is the token for the sections after these.
pub fn section_list_with(contents: Vec<Value>, header: Option<Value>, next: Option<Value>) -> Value {
    let list = json!({ "contents": contents }).with("header", header).with("continuations", next.map(|token| continuations(&token)));
    json!({ "sectionListRenderer": list })
}

pub fn tab(content: Value) -> Value {
    json!({ "tabRenderer": { "selected": true, "content": content } })
}

/// The usual page: one column of sections.
pub fn single_column(section_list: Value) -> Value {
    json!({ "contents": { "singleColumnBrowseResultsRenderer": { "tabs": [tab(section_list)] } } })
}
