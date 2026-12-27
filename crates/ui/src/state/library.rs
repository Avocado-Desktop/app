use std::collections::HashMap;

use avocado_innertube::{Endpoint, LikeButtonRenderer, LikeEndpoint, LikeStatus, LikeTarget, MenuRenderer, Renderer};
use gpui_kit::{App, Context, EventEmitter, Window};
use serde_json::{Value, json};

use super::{stores, toast};
use crate::actions::dispatch;

pub enum LibraryEvent {
    /// Pages show something else now.
    Edited,
    /// All of them, since a playlist can be on any.
    PlaylistDeleted,
}

/// By video id.
pub type Ratings = HashMap<String, LikeStatus>;

/// Ratings made since the background process started. Responses carry the status they were built with, so anything drawn from an
/// older response asks here first.
pub struct Library {
    ratings: Ratings,
    /// What was pressed in menus of the library's server, and in which order.
    pressed: HashMap<String, usize>,
}
impl EventEmitter<LibraryEvent> for Library {}

impl Library {
    pub fn new(ratings: Ratings) -> Self {
        Self { ratings, pressed: HashMap::new() }
    }
    pub fn ratings(&self) -> &Ratings {
        &self.ratings
    }
    /// Those of another profile are none of its business.
    pub fn forget(&mut self, cx: &mut Context<Self>) {
        self.ratings.clear();
        self.pressed.clear();
        cx.notify();
    }
    pub fn status(&self, button: &LikeButtonRenderer) -> LikeStatus {
        self.rating(button.target.video_id.as_deref()).unwrap_or(button.like_status)
    }
    pub fn rating(&self, video_id: Option<&str>) -> Option<LikeStatus> {
        self.ratings.get(video_id?).copied()
    }
    fn set(&mut self, video_id: &str, status: Option<LikeStatus>, cx: &mut Context<Self>) {
        match status {
            Some(status) => self.ratings.insert(video_id.into(), status),
            None => self.ratings.remove(video_id),
        };
        cx.notify();
    }

    pub fn rate(&mut self, target: LikeTarget, status: LikeStatus, cx: &mut Context<Self>) {
        let before = self.rating(target.video_id.as_deref());
        if let Some(video_id) = &target.video_id {
            self.set(video_id, Some(status), cx);
        }
        let (endpoint, for_song) = match status {
            LikeStatus::Like => ("like/like", "Saved to liked songs"),
            LikeStatus::Dislike => ("like/dislike", ""),
            LikeStatus::Indifferent => ("like/removelike", "Rating removed"),
        };
        let said = match (&target.video_id, status) {
            (Some(_), _) => for_song,
            (None, LikeStatus::Like) => "Saved to library",
            (None, _) => "Removed from library",
        };
        self.write(endpoint, json!({ "target": target }), said, cx, move |this, answer, cx| {
            // Unless it has been rated once more since
            if let (None, Some(video_id)) = (answer, &target.video_id)
                && this.rating(Some(video_id)) == Some(status)
            {
                this.set(video_id, before, cx);
            }
        });
    }

    /// Sends back what a menu said it means.
    pub fn press(&mut self, token: String, cx: &mut Context<Self>) {
        self.write("feedback", json!({ "feedbackTokens": [token] }), "Library updated", cx, move |this, answer, _| {
            if answer.is_some() {
                let count = this.pressed.len() + this.pressed.values().max().copied().unwrap_or_default();
                this.pressed.insert(token, count + 1);
            }
        });
    }
    /// Which of the two of an entry was pressed last, if any was since the page came.
    pub fn is_pressed(&self, first: &str, second: Option<&str>) -> Option<bool> {
        let order = |token: &str| self.pressed.get(token);
        let (first, second) = (order(first), second.and_then(order));
        (first.is_some() || second.is_some()).then(|| first > second)
    }

    /// Makes a call that changes the library, reports it, and has visible pages refetched. `then` gets the answer, if there was one.
    pub fn write(
        &mut self,
        endpoint: &'static str,
        body: Value,
        success: impl Into<String>,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Option<Value>, &mut Context<Self>) + 'static,
    ) {
        let (answer, success) = (stores(cx).api.post::<Value>(endpoint, body), success.into());
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match &answer {
                    Ok(_) => {
                        let deleted = endpoint == "playlist/delete";
                        cx.emit(if deleted { LibraryEvent::PlaylistDeleted } else { LibraryEvent::Edited });
                        if !success.is_empty() {
                            toast(success, cx);
                        }
                    }
                    Err(error) => toast(error.to_string(), cx),
                }
                then(this, answer.ok(), cx);
            });
        })
        .detach();
    }
}

/// The rating control inside a menu, or one worked out from its “Add to liked songs” entry.
pub fn like_button_of(menu: Option<&MenuRenderer>, video_id: Option<&str>) -> Option<LikeButtonRenderer> {
    let menu = menu?;
    let button = menu.top_level_buttons.iter().find_map(|node| match node {
        Renderer::LikeButtonRenderer(button) => Some((**button).clone()),
        _ => None,
    });
    if button.is_some() {
        return button;
    }
    let target = LikeTarget { video_id: Some(video_id?.into()), playlist_id: None };
    menu.items.iter().find_map(|node| {
        let Renderer::ToggleMenuServiceItemRenderer(item) = node else { return None };
        match item.default_icon.as_ref()?.icon_type.as_str() {
            // Songs that are already liked come with the entry the other way round
            "UNFAVORITE" => {
                let dislike = Endpoint::Like(LikeEndpoint { status: LikeStatus::Dislike, target: target.clone() });
                let service_endpoints = vec![item.toggled_service_endpoint.clone()?, item.default_service_endpoint.clone()?, dislike];
                Some(LikeButtonRenderer { target: target.clone(), like_status: LikeStatus::Like, service_endpoints, ..Default::default() })
            }
            "FAVORITE" => Some(LikeButtonRenderer {
                target: target.clone(),
                like_command: item.default_service_endpoint.clone(),
                dislike_navigation_endpoint: item.default_service_endpoint.clone(),
                ..Default::default()
            }),
            _ => None,
        }
    })
}

/// Presses a thumb. Pressing the active one takes the rating back.
pub fn press(button: &LikeButtonRenderer, wanted: LikeStatus, window: &mut Window, cx: &mut App) {
    let status = if stores(cx).library.read(cx).status(button) == wanted { LikeStatus::Indifferent } else { wanted };
    let service = button.service_endpoints.iter().find(|e| matches!(e, Endpoint::Like(like) if like.status == status));
    let prompt = if wanted == LikeStatus::Like { &button.like_command } else { &button.dislike_navigation_endpoint };
    if let Some(endpoint) = service.or(prompt.as_ref()) {
        dispatch(endpoint, None, window, cx);
    }
}
