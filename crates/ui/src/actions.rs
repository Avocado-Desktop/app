//! What clicks and keys do.
use std::collections::HashSet;

use avocado_daemon::protocol::{Command, ItemId, SPEEDS};
use avocado_innertube::{ChannelsEndpoint, Endpoint, LikeStatus, LikeTarget, Renderer};
use gpui_kit::{App, AsyncWindowContext, FocusHandle, InteractiveElement, KeyBinding, Window, actions};
use serde::Deserialize;
use serde_json::json;

use crate::{
    state::{Place, ReloadSections, like_button_of, press, stores, toast},
    view::{
        dialogs::{self, Dialog},
        settings,
    },
};

actions!(
    avocado,
    [
        PlayPause,
        PlayPauseWithSpace,
        PreviousSong,
        NextSong,
        Back10,
        Forward10,
        Back10WithArrow,
        Forward10WithArrow,
        Shuffle,
        ChangeRepeat,
        Faster,
        Slower,
        Stop,
        ToggleFullscreen,
        VolumeUp,
        VolumeDown,
        Mute,
        Like,
        Dislike,
        TogglePlayerPage,
        ClosePlayerPage,
        Search,
        ShowShortcuts,
        ShowSettings,
        GoHome,
        GoExplore,
        GoLibrary,
        GoBack,
        GoForward,
        CloseWindow
    ]
);

/// The keys as shown, and what they do.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Space or ;", "Play or pause"),
    ("J", "Previous song"),
    ("K", "Next song"),
    ("H or ←", "Back 10 seconds"),
    ("L or →", "Forward 10 seconds"),
    ("S", "Turn shuffle on or off"),
    ("R", "Change repeat"),
    ("< or >", "Slower or faster"),
    ("X", "Stop"),
    ("=", "Volume up"),
    ("-", "Volume down"),
    ("M", "Mute"),
    ("+", "Like"),
    ("_", "Dislike"),
    ("Q", "Open or close the player page"),
    ("F or F11", "Enter or leave full screen"),
    ("/", "Search"),
    ("?", "Show shortcuts"),
    ("Ctrl+,", "Settings"),
    ("G then H", "Go to home"),
    ("G then E", "Go to explore"),
    ("G then L", "Go to library"),
    ("Alt+← or →", "Back or forward"),
    ("Alt+↑ or ↓", "Move the focused song in the queue"),
];

/// The part of the window that isn't a dialog.
pub const CONTEXT: &str = "Avocado";

pub fn bind_keys(cx: &mut App) {
    // Letters are for typing while a text field, or a menu, has the focus
    let idle = Some("Avocado && !Input && !PopupMenu");
    let anywhere = Some(CONTEXT);
    let (search, close, settings) = if cfg!(target_os = "macos") { ("cmd-f", "cmd-w", "cmd-,") } else { ("ctrl-f", "ctrl-w", "ctrl-,") };
    cx.bind_keys([
        KeyBinding::new("space", PlayPauseWithSpace, idle),
        KeyBinding::new(";", PlayPause, idle),
        KeyBinding::new("j", PreviousSong, idle),
        KeyBinding::new("k", NextSong, idle),
        KeyBinding::new("h", Back10, idle),
        KeyBinding::new("l", Forward10, idle),
        KeyBinding::new("left", Back10WithArrow, idle),
        KeyBinding::new("right", Forward10WithArrow, idle),
        KeyBinding::new("s", Shuffle, idle),
        KeyBinding::new("r", ChangeRepeat, idle),
        KeyBinding::new("<", Slower, idle),
        KeyBinding::new(">", Faster, idle),
        KeyBinding::new("x", Stop, idle),
        KeyBinding::new("f", ToggleFullscreen, idle),
        KeyBinding::new("f11", ToggleFullscreen, anywhere),
        KeyBinding::new("=", VolumeUp, idle),
        KeyBinding::new("-", VolumeDown, idle),
        KeyBinding::new("m", Mute, idle),
        KeyBinding::new("+", Like, idle),
        KeyBinding::new("_", Dislike, idle),
        KeyBinding::new("q", TogglePlayerPage, idle),
        KeyBinding::new("i", TogglePlayerPage, idle),
        KeyBinding::new("escape", ClosePlayerPage, idle),
        KeyBinding::new("/", Search, idle),
        KeyBinding::new("?", ShowShortcuts, idle),
        KeyBinding::new("g h", GoHome, idle),
        KeyBinding::new("g e", GoExplore, idle),
        KeyBinding::new("g l", GoLibrary, idle),
        KeyBinding::new("alt-left", GoBack, anywhere),
        KeyBinding::new("alt-right", GoForward, anywhere),
        KeyBinding::new(search, Search, anywhere),
        KeyBinding::new(close, CloseWindow, anywhere),
        KeyBinding::new(settings, ShowSettings, anywhere),
    ]);
}

/// What works while the profile is locked too: only the sound. `resting` has the focus while no control does.
pub fn handle_sound<E: InteractiveElement>(element: E, resting: &FocusHandle) -> E {
    /// A focused control wants this key for itself: Space presses a button, arrows move a slider.
    fn unless_on_control(resting: &FocusHandle, command: Command) -> impl Fn(&mut Window, &mut App) + 'static {
        let resting = resting.clone();
        move |window, cx| {
            if window.focused(cx).is_some_and(|focused| focused != resting) { cx.propagate() } else { send(command.clone(), cx) }
        }
    }
    let space = unless_on_control(resting, Command::Toggle);
    let left = unless_on_control(resting, Command::SeekBy(-10.));
    let right = unless_on_control(resting, Command::SeekBy(10.));
    element
        .on_action(move |_: &PlayPauseWithSpace, window, cx| space(window, cx))
        .on_action(move |_: &Back10WithArrow, window, cx| left(window, cx))
        .on_action(move |_: &Forward10WithArrow, window, cx| right(window, cx))
        .on_action(|_: &PlayPause, _, cx| send(Command::Toggle, cx))
        .on_action(|_: &PreviousSong, _, cx| send(Command::Previous, cx))
        .on_action(|_: &NextSong, _, cx| send(Command::Next, cx))
        .on_action(|_: &Back10, _, cx| send(Command::SeekBy(-10.), cx))
        .on_action(|_: &Forward10, _, cx| send(Command::SeekBy(10.), cx))
        .on_action(|_: &Stop, _, cx| send(Command::Stop, cx))
        .on_action(|_: &ToggleFullscreen, window, _| window.toggle_fullscreen())
        .on_action(|_: &VolumeUp, _, cx| change_volume(10., cx))
        .on_action(|_: &VolumeDown, _, cx| change_volume(-10., cx))
        .on_action(|_: &Mute, _, cx| toggle_mute(cx))
}
/// Everything but [`Search`] and [`CloseWindow`].
pub fn handle<E: InteractiveElement>(element: E, resting: &FocusHandle) -> E {
    handle_sound(element, resting)
        .on_action(|_: &Shuffle, _, cx| toggle_shuffle(cx))
        .on_action(|_: &ChangeRepeat, _, cx| send(Command::CycleRepeat, cx))
        .on_action(|_: &Faster, _, cx| change_speed(true, cx))
        .on_action(|_: &Slower, _, cx| change_speed(false, cx))
        .on_action(|_: &Like, window, cx| rate_current(LikeStatus::Like, window, cx))
        .on_action(|_: &Dislike, window, cx| rate_current(LikeStatus::Dislike, window, cx))
        .on_action(|_: &TogglePlayerPage, _, cx| toggle_player_page(cx))
        .on_action(|_: &ClosePlayerPage, _, cx| stores(cx).router.clone().update(cx, |router, cx| router.close_watch(cx)))
        .on_action(|_: &ShowShortcuts, window, cx| dialogs::open(Dialog::Shortcuts, window, cx))
        .on_action(|_: &ShowSettings, window, cx| settings::open(window, cx))
        .on_action(|_: &GoHome, _, cx| go(Place::home(), cx))
        .on_action(|_: &GoExplore, _, cx| go(Place::browse(crate::state::EXPLORE), cx))
        .on_action(|_: &GoLibrary, _, cx| go(Place::browse(crate::state::LIBRARY), cx))
        .on_action(|_: &GoBack, _, cx| stores(cx).router.clone().update(cx, |router, cx| router.back(cx)))
        .on_action(|_: &GoForward, _, cx| stores(cx).router.clone().update(cx, |router, cx| router.forward(cx)))
}

pub fn send(command: Command, cx: &App) {
    stores(cx).player.read(cx).send(command);
}
pub fn go(place: Place, cx: &mut App) {
    stores(cx).router.clone().update(cx, |router, cx| router.go(place, cx));
}
pub fn toggle_player_page(cx: &mut App) {
    let anything = stores(cx).player.read(cx).current().is_some();
    stores(cx).router.clone().update(cx, |router, cx| {
        if router.watching() {
            router.close_watch(cx);
        } else if anything {
            router.watch(cx);
        }
    });
}
pub fn toggle_shuffle(cx: &mut App) {
    send(Command::SetShuffle(!stores(cx).player.read(cx).status().shuffle), cx);
}
fn change_speed(up: bool, cx: &mut App) {
    let now = stores(cx).player.read(cx).status().speed;
    let next = if up { SPEEDS.into_iter().find(|speed| *speed > now) } else { SPEEDS.into_iter().rfind(|speed| *speed < now) };
    if let Some(speed) = next {
        send(Command::SetSpeed(speed), cx);
        // The button that shows it may be folded away
        toast(format!("Speed: {}", speed_label(speed)), cx);
    }
}
pub fn speed_label(speed: f64) -> String {
    if speed == 1. { "Normal".into() } else { format!("{speed}×") }
}
fn change_volume(by: f32, cx: &mut App) {
    stores(cx).player.clone().update(cx, |player, cx| player.set_volume(player.status().volume + by, false, cx));
}
pub fn toggle_mute(cx: &mut App) {
    stores(cx).player.clone().update(cx, |player, cx| player.set_volume(player.status().volume, !player.status().muted, cx));
}
fn rate_current(status: LikeStatus, window: &mut Window, cx: &mut App) {
    let Some(item) = stores(cx).player.read(cx).current().cloned() else { return };
    if let Some(button) = like_button_of(item.song.menu.as_deref(), Some(&item.song.video_id)) {
        press(&button, status, window, cx);
    }
}

/// What ids of a song's credits start with. They come as a dialog.
const CREDITS: &str = "MPTC";
/// Where YouTube Music sells Premium.
const UPGRADE: &str = "SPunlimited";

/// Turns an endpoint inside a response into behaviour. `item` is the queue row it came from, if any: a song can be queued twice.
pub fn dispatch(endpoint: &Endpoint, item: Option<ItemId>, window: &mut Window, cx: &mut App) {
    let library = stores(cx).library.clone();
    match endpoint {
        // These aren't pages here
        Endpoint::Browse(page) if page.browse_id.starts_with(CREDITS) => {
            dialogs::open(Dialog::Credits { id: page.browse_id.clone() }, window, cx)
        }
        Endpoint::Browse(page) if page.browse_id == UPGRADE => cx.open_url("https://music.youtube.com/music_premium"),
        Endpoint::Browse(_) | Endpoint::Search(_) => {
            if let Some(place) = Place::of(endpoint) {
                go(place, cx);
            }
        }
        Endpoint::ReloadSections(token) => stores(cx).router.clone().update(cx, |_, cx| cx.emit(ReloadSections(token.clone()))),
        Endpoint::Modal(modal) => {
            if let Some(prompt) = &modal.modal.modal_with_title_and_button_renderer {
                dialogs::open(Dialog::Prompt(Box::new(prompt.clone())), window, cx);
            }
        }
        Endpoint::Confirm(question) => match question.action() {
            // These ask by themselves, or can't be done
            Some(action @ (Endpoint::DeletePlaylist(_) | Endpoint::Unknown(_))) => dispatch(action, item, window, cx),
            Some(_) => dialogs::open(Dialog::Confirm(question.clone()), window, cx),
            None => toast("Not implemented: a question without an answer", cx),
        },
        // The button that has it opens it
        Endpoint::Menu(_) => {}
        Endpoint::Watch(watch) | Endpoint::WatchPlaylist(watch) => send(Command::Load(watch.clone()), cx),
        Endpoint::Url(link) => {
            if link.url.starts_with("https://") || link.url.starts_with("http://") {
                cx.open_url(&link.url);
            }
        }
        Endpoint::Like(like) => library.update(cx, |library, cx| library.rate(like.target.clone(), like.status, cx)),
        Endpoint::Subscribe(e) => write("subscription/subscribe", channels(e), "Subscription added", cx),
        Endpoint::Unsubscribe(e) => write("subscription/unsubscribe", channels(e), "Subscription removed", cx),
        Endpoint::QueueAdd(add) => send(Command::Add { target: add.queue_target.clone(), next: add.plays_next() }, cx),
        Endpoint::RemoveFromQueue => {
            if let Some(item) = item {
                send(Command::Remove(item), cx);
            }
        }
        Endpoint::QueueUpdate(update) => {
            if let Some(watch) = update.fetch_contents_command.as_deref().and_then(Endpoint::watch) {
                send(Command::Retune(watch.clone()), cx);
            }
        }
        Endpoint::SaveQueue => {
            let mut seen = HashSet::new();
            let queue = stores(cx).player.read(cx).queue().iter().map(|item| item.song.video_id.clone());
            let video_ids = queue.filter(|id| seen.insert(id.clone())).collect();
            dialogs::open(Dialog::Add { video_ids }, window, cx);
        }
        Endpoint::AddToPlaylist(target) => add_to_playlist(target, window, cx),
        Endpoint::CreatePlaylist(e) => dialogs::open(Dialog::Create { video_ids: e.video_ids.clone() }, window, cx),
        Endpoint::EditPlaylistDetails(e) => dialogs::open(Dialog::Edit { playlist_id: e.playlist_id.clone() }, window, cx),
        Endpoint::DeletePlaylist(e) => dialogs::open(Dialog::Delete { playlist_id: e.playlist_id.clone() }, window, cx),
        Endpoint::PlaylistEdit(edit) => write("browse/edit_playlist", edit.clone(), "Playlist updated", cx),
        Endpoint::Share(e) => dialogs::open(Dialog::Share { entity: e.serialized_share_entity.clone() }, window, cx),
        Endpoint::Feedback(feedback) => library.update(cx, |library, cx| library.press(feedback.feedback_token.clone(), cx)),
        Endpoint::SignIn => toast("That needs a Google account. Add a profile to sign in with one.", cx),
        Endpoint::Unknown(name) => toast(format!("Not implemented: {name}"), cx),
    }
}

fn channels(endpoint: &ChannelsEndpoint) -> serde_json::Value {
    let mut body = json!({ "channelIds": endpoint.channel_ids });
    if let Some(params) = &endpoint.params {
        body["params"] = params.as_str().into();
    }
    body
}
pub fn write(endpoint: &'static str, body: serde_json::Value, success: &str, cx: &mut App) {
    stores(cx).library.clone().update(cx, |library, cx| library.write(endpoint, body, success, cx, |_, _, _| {}));
}

/// Songs are added one by one, so for an album or playlist this first asks which they are.
fn add_to_playlist(target: &LikeTarget, window: &mut Window, cx: &mut App) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Songs {
        queue_datas: Vec<Song>,
    }
    #[derive(Deserialize)]
    struct Song {
        content: Renderer,
    }
    if let Some(video_id) = &target.video_id {
        return dialogs::open(Dialog::Add { video_ids: vec![video_id.clone()] }, window, cx);
    }
    let songs = stores(cx).api.post::<Songs>("music/get_queue", json!({ "playlistId": target.playlist_id }));
    window
        .spawn(cx, async move |cx: &mut AsyncWindowContext| {
            let songs = songs.await;
            let _ = cx.update(|window, cx| match songs {
                Err(error) => toast(error.to_string(), cx),
                Ok(Songs { queue_datas }) => {
                    let ids = queue_datas.into_iter().filter_map(|song| match song.content {
                        Renderer::PlaylistPanelVideoRenderer(song) => Some(song.video_id),
                        _ => None,
                    });
                    let video_ids: Vec<_> = ids.collect();
                    if !video_ids.is_empty() {
                        dialogs::open(Dialog::Add { video_ids }, window, cx);
                    }
                }
            });
        })
        .detach();
}
