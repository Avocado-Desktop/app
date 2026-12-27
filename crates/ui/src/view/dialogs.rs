//! Questions, forms and lists that lie over the window.
use avocado_innertube::{
    AddToPlaylistResponse, ButtonRenderer, CreatePlaylistResponse, DismissableDialogRenderer, PageResponse, PlaylistAddToOptionRenderer,
    Prompt, Question, Renderer, Text, share_url,
};
use gpui_kit::{
    AnyElement, App, AppContext, ClipboardItem, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window,
    base::TestSupportExt,
    component::{
        ActiveTheme, WindowExt,
        input::{Input, InputState, Textarea, TextareaState},
    },
    div,
    prelude::FluentBuilder,
    px, relative,
};
use serde_json::{Value, json};

use super::{
    nodes::button,
    page::waiting,
    parts::{Corners, Pill, disabled, picture, pill, text_pill, thumbnail},
    text::rich,
};
use crate::{
    actions::{SHORTCUTS, dispatch, go, write},
    assets::icon,
    state::{LIBRARY, Place, stores, toast},
    theme::{Typography, u},
};

pub enum Dialog {
    /// Something the listener has to do elsewhere first, such as signing in.
    Prompt(Box<Prompt>),
    /// What YouTube Music wants to be asked first.
    Confirm(Box<Question>),
    Text {
        title: String,
        body: Text,
    },
    /// Who made a song.
    Credits {
        id: String,
    },
    Share {
        entity: String,
    },
    Add {
        video_ids: Vec<String>,
    },
    Create {
        video_ids: Vec<String>,
    },
    Edit {
        playlist_id: String,
    },
    Delete {
        playlist_id: String,
    },
    Shortcuts,
}

pub fn open(dialog: Dialog, window: &mut Window, cx: &mut App) {
    let content = cx.new(|cx| Content::new(dialog, window, cx));
    show(content, Content::confirm, window, cx);
}
/// In the frame of all small dialogs. `confirm`: what Enter does.
pub fn show<T: Render>(content: Entity<T>, confirm: fn(&mut T, &mut Window, &mut Context<T>), window: &mut Window, cx: &mut App) {
    // One at a time: a step to another one replaces the first
    window.close_all_dialogs(cx);
    window.open_dialog(cx, move |frame, _, cx| {
        let confirming = content.clone();
        frame
            .w(px(480.))
            .max_w(px(480.))
            .p_6()
            .bg(cx.theme().status_bar)
            .close_button(false)
            .overlay_closable(true)
            .on_ok(move |_, window, cx| {
                confirming.update(cx, |content, cx| confirm(content, window, cx));
                // Closes itself, if it had what it needs
                false
            })
            .child(content.clone())
    });
}

struct Content {
    dialog: Dialog,
    /// What has to be fetched first is there.
    ready: bool,
    link: String,
    options: Vec<PlaylistAddToOptionRenderer>,
    credits: Option<DismissableDialogRenderer>,
    title: Entity<InputState>,
    description: Entity<TextareaState>,
}

impl Content {
    fn new(dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx));
        let description = cx.new(|cx| TextareaState::new(window, cx));
        let mut this = Self { dialog, ready: true, link: String::new(), options: vec![], credits: None, title, description };
        this.prepare(window, cx);
        this
    }
    /// Fetches what is to be shown, and closes the dialog when that fails.
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let request = match &self.dialog {
            Dialog::Share { entity } => ("share/get_share_panel", json!({ "serializedSharedEntity": entity })),
            Dialog::Add { video_ids } => ("playlist/get_add_to_playlist", json!({ "videoIds": video_ids })),
            Dialog::Credits { id } => Place::browse(id).request(),
            Dialog::Edit { playlist_id } => Place::playlist(playlist_id).request(),
            Dialog::Prompt(_)
            | Dialog::Confirm(_)
            | Dialog::Text { .. }
            | Dialog::Create { .. }
            | Dialog::Delete { .. }
            | Dialog::Shortcuts => return,
        };
        self.ready = false;
        let answer = stores(cx).api.post::<Value>(request.0, request.1);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let received = answer.and_then(|json| Ok(this.receive(json, window, cx)?));
                if let Err(error) = received {
                    window.close_dialog(cx);
                    toast(error.to_string(), cx);
                }
                this.ready = true;
                cx.notify();
            });
        })
        .detach();
    }
    fn receive(&mut self, answer: Value, window: &mut Window, cx: &mut Context<Self>) -> serde_json::Result<()> {
        match &self.dialog {
            Dialog::Share { .. } => self.link = share_url(&answer).unwrap_or_default().to_owned(),
            Dialog::Add { .. } => {
                let answer: AddToPlaylistResponse = serde_json::from_value(answer)?;
                let first = answer.contents.into_iter().next();
                self.options = first.map(|list| list.0.playlists.into_iter().map(|option| option.0).collect()).unwrap_or_default();
            }
            Dialog::Credits { .. } => {
                let answer: PageResponse = serde_json::from_value(answer)?;
                self.credits = Some(answer.into_dialog().ok_or_else(|| serde::de::Error::custom("The credits could not be read."))?);
            }
            Dialog::Edit { .. } => {
                // Without them, saving would empty the playlist's description
                let found = details(&serde_json::from_value(answer)?);
                let (title, description) = found.ok_or_else(|| serde::de::Error::custom("The playlist’s details could not be read."))?;
                self.title.update(cx, |input, cx| {
                    input.set_value(title, window, cx);
                    input.focus(window, cx);
                });
                self.description.update(cx, |input, cx| input.set_value(description, window, cx));
            }
            _ => {}
        }
        Ok(())
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready {
            return;
        }
        match &self.dialog {
            Dialog::Prompt(_) | Dialog::Text { .. } | Dialog::Credits { .. } | Dialog::Shortcuts => window.close_dialog(cx),
            Dialog::Confirm(question) => {
                let action = question.action().cloned();
                window.close_dialog(cx);
                if let Some(action) = action {
                    dispatch(&action, None, window, cx);
                }
            }
            Dialog::Add { .. } => {}
            Dialog::Share { .. } => {
                if !self.link.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.link.clone()));
                    toast("Link copied", cx);
                    window.close_dialog(cx);
                }
            }
            Dialog::Create { video_ids } => {
                let (title, description) = self.details(cx);
                if title.is_empty() {
                    return self.title.update(cx, |input, cx| input.focus(window, cx));
                }
                window.close_dialog(cx);
                let empty = video_ids.is_empty();
                let said = if empty { "Playlist created".to_owned() } else { format!("Saved to {title}") };
                let body = json!({ "title": title, "description": description, "videoIds": video_ids, "privacyStatus": "PRIVATE" });
                stores(cx).library.clone().update(cx, |library, cx| {
                    library.write("playlist/create", body, said, cx, move |_, answer, cx| {
                        let created = answer.and_then(|json| serde_json::from_value::<CreatePlaylistResponse>(json).ok());
                        if let Some(created) = created.filter(|_| empty) {
                            go(Place::playlist(&created.playlist_id), cx);
                        }
                    });
                });
            }
            Dialog::Edit { playlist_id } => {
                let (title, description) = self.details(cx);
                if title.is_empty() {
                    return self.title.update(cx, |input, cx| input.focus(window, cx));
                }
                window.close_dialog(cx);
                let actions = json!([
                    { "action": "ACTION_SET_PLAYLIST_NAME", "playlistName": title },
                    { "action": "ACTION_SET_PLAYLIST_DESCRIPTION", "playlistDescription": description },
                ]);
                write("browse/edit_playlist", json!({ "playlistId": playlist_id, "actions": actions }), "Playlist updated", cx);
            }
            Dialog::Delete { playlist_id } => {
                window.close_dialog(cx);
                // Leave the playlist's own page first, so it isn't refetched once gone
                if stores(cx).router.read(cx).place().playlist_id() == Some(playlist_id) {
                    go(Place::browse(LIBRARY), cx);
                }
                write("playlist/delete", json!({ "playlistId": playlist_id }), "Playlist deleted", cx);
            }
        }
    }
    fn details(&self, cx: &App) -> (String, String) {
        (self.title.read(cx).value().trim().to_owned(), self.description.read(cx).value().trim().to_owned())
    }
    fn add_to(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Dialog::Add { video_ids }, Some(playlist)) = (&self.dialog, self.options.get(index)) else { return };
        let actions: Vec<_> = video_ids.iter().map(|id| json!({ "action": "ACTION_ADD_VIDEO", "addedVideoId": id })).collect();
        let body = json!({ "playlistId": playlist.playlist_id, "actions": actions });
        window.close_dialog(cx);
        write("browse/edit_playlist", body, &format!("Saved to {}", playlist.title.plain()), cx);
    }

    fn form(&self, name: &'static str, confirm: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let field = |name: &'static str, input: AnyElement| {
            div().flex().flex_col().gap_2().mt_4().text_sm().text_color(theme.muted_foreground).child(name).child(input)
        };
        let title = Input::new(&self.title).aria_label("Title").text_color(theme.foreground).into_any_element();
        let description =
            Textarea::new(&self.description).aria_label("Description").h(u(84.)).text_color(theme.foreground).into_any_element();
        div()
            .child(heading(name))
            .child(field("Title", title))
            .child(field("Description", description))
            .child(actions().child(close("Cancel", cx)).child(self.confirming(confirm, cx)))
            .into_any_element()
    }
    fn confirming(&self, name: &'static str, cx: &mut Context<Self>) -> AnyElement {
        text_pill("confirm", Pill::Solid, name, cx).on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))).into_any_element()
    }
    fn options(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let options = self.options.iter().enumerate().map(|(i, option)| {
            let name: SharedString = option.title.plain().into();
            let art = option.thumbnail.as_ref().and_then(|list| list.at_least(48.));
            div()
                .id(SharedString::from(option.playlist_id.clone()))
                .test_support()
                .flex()
                .items_center()
                .gap_4()
                .px_6()
                .py_2()
                .tab_index(0)
                .role(gpui_kit::Role::Button)
                .aria_label(name.clone())
                .hover(|s| s.bg(theme.secondary))
                .focus_visible(|s| s.bg(theme.secondary))
                .on_click(cx.listener(move |this, _, window, cx| this.add_to(i, window, cx)))
                .child(div().size_12().flex_none().child(picture(art, Corners::Radius(2.), false, cx)))
                .child(div().flex_1().min_w_0().child(div().truncate().child(name)).children(
                    option.short_byline_text.as_ref().map(|text| div().truncate().text_color(theme.muted_foreground).child(text.plain())),
                ))
                .when(option.contains_selected_videos == "ALL", |this| this.child(icon("CHECK", 20.)))
        });
        div().id("options").mx(px(-24.)).max_h(u(320.)).overflow_y_scroll().children(options.collect::<Vec<_>>()).into_any_element()
    }
}

pub fn heading(text: impl IntoElement) -> Div {
    div().display(24.).mb_4().child(text)
}
pub fn actions() -> Div {
    div().flex().justify_end().gap_2().mt_6()
}
pub fn close(name: &'static str, cx: &App) -> AnyElement {
    text_pill("close", Pill::Text, name, cx).on_click(|_, window, cx| window.close_dialog(cx)).into_any_element()
}

impl Render for Content {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        if !self.ready && !matches!(self.dialog, Dialog::Share { .. }) {
            return waiting(cx);
        }
        let body = match &self.dialog {
            Dialog::Text { title, body } => {
                let text =
                    div().id("body").max_h(window.viewport_size().height * 0.6).overflow_y_scroll().text_sm().line_height(relative(1.5));
                let text = text.child(rich("text", [body]));
                div().child(heading(title.clone())).child(text).child(actions().child(close("Close", cx)))
            }
            Dialog::Credits { .. } => {
                let Some(credits) = &self.credits else { return waiting(cx) };
                let song = credits.metadata.as_deref().map(|song| {
                    let art = song.thumbnail.as_deref().map(|art| div().size_12().flex_none().child(thumbnail(art, 4., cx)));
                    let name = div().truncate().font_weight(FontWeight::MEDIUM).child(song.title.plain());
                    let by = song.subtitle.as_ref().map(|by| div().truncate().text_color(theme.muted_foreground).child(by.plain()));
                    div().flex().items_center().gap_4().mb_4().children(art).child(div().flex_1().min_w_0().child(name).children(by))
                });
                let parts = credits.sections.iter().map(|part| {
                    let title = div().text_sm().text_color(theme.muted_foreground).child(part.title.plain());
                    div().child(title).children(part.subtitle.as_ref().map(|names| div().whitespace_normal().child(names.plain())))
                });
                let list = div().id("body").flex().flex_col().gap_4().max_h(window.viewport_size().height * 0.5).overflow_y_scroll();
                let list = list.children(parts.collect::<Vec<_>>());
                div().child(heading(credits.title.clone())).children(song).child(list).child(actions().child(close("Close", cx)))
            }
            Dialog::Prompt(prompt) => {
                let Prompt { title, content, button: action } = &**prompt;
                let title = title.as_ref().map(|text| heading(rich("title", [text])));
                let content = content.as_ref().map(|text| div().line_height(relative(1.5)).child(rich("content", [text])));
                let action = action.as_deref().and_then(|data: &ButtonRenderer| button("action", data, cx));
                // Whatever it does, the question is answered
                let action = action.map(|action| div().id("answer").on_click(|_, window, cx| window.close_dialog(cx)).child(action));
                div().children(title).children(content).child(actions().child(close("Not now", cx)).children(action))
            }
            Dialog::Confirm(question) => {
                let title = question.title.as_ref().map(|text| heading(rich("title", [text])));
                let messages = question.dialog_messages.iter().enumerate();
                let messages = messages.map(|(i, text)| div().line_height(relative(1.5)).child(rich(("message", i), [text])));
                let name = question.confirm_button.as_deref().and_then(|button| button.text.as_ref()).map(Text::plain);
                let yes = text_pill("confirm", Pill::Solid, name.unwrap_or_else(|| "Continue".into()), cx);
                let yes = yes.on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx)));
                div().children(title).children(messages).child(actions().child(close("Cancel", cx)).child(yes))
            }
            Dialog::Share { .. } => {
                let link: SharedString = if self.link.is_empty() { "…".into() } else { self.link.clone().into() };
                let field = div().w_full().p_3().rounded(theme.radius).border_1().border_color(theme.input).bg(theme.secondary).truncate();
                let copy = disabled(text_pill("confirm", Pill::Solid, "Copy", cx), self.link.is_empty());
                let copy = copy.on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx)));
                div().child(heading("Share")).child(field.child(link)).child(actions().child(close("Close", cx)).child(copy))
            }
            Dialog::Add { video_ids } => {
                let ids = video_ids.clone();
                let create =
                    pill("create", Pill::Solid, cx).accessibility_label("New playlist").child(icon("ADD", 20.)).child("New playlist");
                let create = create.on_click(move |_, window, cx| open(Dialog::Create { video_ids: ids.clone() }, window, cx));
                let muted = |text: String| div().mb_2().text_color(theme.muted_foreground).child(text);
                div()
                    .child(heading("Save to playlist"))
                    .when(video_ids.len() > 1, |this| this.child(muted(format!("{} songs", video_ids.len()))))
                    .when(self.options.is_empty(), |this| this.child(muted("You have no playlists yet.".into())))
                    .child(self.options(cx))
                    .child(actions().child(close("Cancel", cx)).child(create))
            }
            Dialog::Create { .. } => div().child(self.form("New playlist", "Create", cx)),
            Dialog::Edit { .. } => div().child(self.form("Edit playlist", "Save", cx)),
            Dialog::Delete { .. } => div()
                .child(heading("Delete playlist"))
                .child(div().line_height(relative(1.5)).child("This removes the playlist for good. The songs in it aren’t deleted."))
                .child(actions().child(close("Cancel", cx)).child(self.confirming("Delete", cx))),
            Dialog::Shortcuts => {
                let rows = SHORTCUTS.iter().map(|(keys, does)| {
                    let keys = div().w(u(120.)).flex_none().font_weight(FontWeight::MEDIUM).child(*keys);
                    div().flex().gap_6().child(keys).child(div().text_color(theme.muted_foreground).child(*does))
                });
                let list = div()
                    .id("shortcuts")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .text_sm()
                    .max_h(window.viewport_size().height * 0.6)
                    .overflow_y_scroll();
                div().child(heading("Keyboard shortcuts")).child(list.children(rows)).child(actions().child(close("Close", cx)))
            }
        };
        body.into_any_element()
    }
}

/// The title and description of a playlist, from its page.
fn details(page: &PageResponse) -> Option<(String, String)> {
    let header = match &page.contents {
        Some(Renderer::TwoColumnBrowseResultsRenderer(root)) => match root.tabs.first().and_then(|tab| tab.content.as_ref()) {
            Some(Renderer::SectionListRenderer(list)) => list.contents.first(),
            _ => None,
        },
        _ => None,
    };
    let Some(Renderer::MusicResponsiveHeaderRenderer(header)) = header else { return None };
    Some((header.title.plain(), header.description.as_ref().map(|shelf| shelf.description.plain()).unwrap_or_default()))
}
