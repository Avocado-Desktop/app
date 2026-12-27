//! Who listens: their pictures, the menu in the top bar, and the forms that change them.
use std::{fs, path::PathBuf};

use anyhow::{Context as _, Result, anyhow};
use avocado_daemon::protocol::{
    Color, Command, ComponentState, NewLogin, Pin, Preference, Profile, ProfileKind, ProfileRequest, SHORTEST_PIN,
};
use avocado_innertube::youtube::Channel;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    PathPromptOptions, Render, Role, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window,
    base::TestSupportExt,
    component::{
        ActiveTheme, WindowExt,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
        progress::Progress,
        radio::{Radio, RadioGroup},
    },
    div, img,
    prelude::FluentBuilder,
    px, relative,
};
use serde_json::Value;

use super::{
    dialogs::{actions, close, heading, show},
    menu::{item_with, menu_item},
    parts::{Pill, Round, disabled, round_with, text_pill},
    settings,
};
use crate::{
    actions::send,
    assets::icon,
    state::{request, stores, toast},
    theme::{Typography, color_of, u},
};

/// The picture of the account, over a disc with the first letter of the name. That stays if there is no picture.
pub fn avatar(profile: &Profile, size: f32, cx: &App) -> Div {
    let letter = profile.name.chars().next().map(|letter| letter.to_uppercase().to_string()).unwrap_or_default();
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(size))
        .rounded_full()
        .bg(color_of(profile.color))
        .text_color(cx.theme().foreground)
        .font_weight(FontWeight::MEDIUM)
        .text_size(u(size * 0.45))
        .relative()
        .child(letter)
        .children(
            profile.photo.clone().map(|photo| img(photo).absolute().inset_0().size_full().rounded_full().object_fit(ObjectFit::Cover)),
        )
}

/// Shows whose library this is, and leads to the others.
pub fn profile_button(cx: &App) -> Option<AnyElement> {
    let current = stores(cx).profiles.read(cx).current()?;
    let label = format!("Profile: {}", current.name);
    let button = round_with("profile", avatar(current, 28., cx), label, Round::default(), cx).tooltip(current.name.clone());
    let menu = button.dropdown_menu_with_anchor(Anchor::TopRight, |menu, _, cx| {
        let profiles = stores(cx).profiles.read(cx);
        let menu = profiles.all().iter().fold(menu.min_w(px(242.)).max_w(px(320.)), |menu, profile| {
            let open = ProfileRequest::Open(profile.id.clone());
            let item = profile_item(profile).checked(profiles.is_current(profile));
            menu.item(item.on_click(move |_, _, cx| request(open.clone(), cx)))
        });
        let locks = profiles.current().is_some_and(|profile| profile.has_pin);
        menu.separator()
            .when(locks, |menu| menu.item(menu_item("Lock now", Some("LOCK")).on_click(|_, _, cx| request(ProfileRequest::Lock, cx))))
            .item(menu_item("Add profile…", Some("ADD")).on_click(|_, window, cx| open(Form::Add, window, cx)))
            .item(menu_item("Manage profiles…", Some("SETTINGS")).on_click(|_, window, cx| settings::open_profiles(window, cx)))
    });
    Some(menu.into_any_element())
}
fn profile_item(profile: &Profile) -> PopupMenuItem {
    let whose = profile.clone();
    item_with(profile.name.clone(), move |cx| Some(avatar(&whose, 20., cx).into_any_element()))
}

#[derive(Clone)]
pub enum Form {
    Add,
    Edit(Profile),
    /// Of the current one, which may have one already.
    SetPin(Profile),
    RemovePin,
    Delete(Profile),
    /// To the server of the current one, once more.
    SignIn,
    /// To the channel of the current one, once more.
    SignInAgain,
    /// Before this many disliked songs are rated 1 star.
    RateDislikes(usize),
}
pub fn open(form: Form, window: &mut Window, cx: &mut App) {
    let content = cx.new(|cx| Content::new(form, window, cx));
    show(content, Content::confirm, window, cx);
}

struct Content {
    form: Form,
    name: Entity<InputState>,
    color: Color,
    /// Where the music of a new one comes from.
    kind: ProfileKind,
    address: Entity<InputState>,
    user: Entity<InputState>,
    /// The password, or the key.
    secret: Entity<InputState>,
    is_key: bool,
    /// Of who signed in with Google, to choose from. Empty before that.
    channels: Vec<Channel>,
    channel: usize,
    /// Others in the network could read the login, which the listener has to allow.
    readable: bool,
    old: Entity<InputState>,
    new: Entity<InputState>,
    again: Entity<InputState>,
    /// The background process is at it.
    busy: bool,
    /// Why it didn't work.
    problem: Option<SharedString>,
}
impl Content {
    fn new(form: Form, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let taken = |color: &Color| stores(cx).profiles.read(cx).all().iter().any(|profile| profile.color == *color);
        let (name, color) = match &form {
            Form::Edit(profile) => (profile.name.clone(), profile.color),
            _ => (String::new(), Color::ALL.into_iter().find(|color| !taken(color)).unwrap_or_default()),
        };
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("https://music.example.com"));
        let user = cx.new(|cx| InputState::new(window, cx));
        let mut hidden = || cx.new(|cx| InputState::new(window, cx).masked(true));
        let (secret, old, new, again) = (hidden(), hidden(), hidden(), hidden());
        for input in [&address, &user, &secret] {
            let changed = |this: &mut Self, _, event: &InputEvent, cx: &mut Context<Self>| {
                if let InputEvent::Change = event {
                    this.ask_again(cx);
                }
            };
            cx.subscribe(input, changed).detach();
        }
        let first = match &form {
            Form::Add | Form::Edit(_) => Some(&name),
            Form::SetPin(profile) if !profile.has_pin => Some(&new),
            Form::SetPin(_) | Form::RemovePin => Some(&old),
            Form::SignIn => Some(&address),
            Form::Delete(_) | Form::RateDislikes(_) | Form::SignInAgain => None,
        };
        if let Some(first) = first.cloned() {
            // The dialog takes the focus when it opens
            window.defer(cx, move |window, cx| first.update(cx, |input, cx| input.focus(window, cx)));
        }
        // How far an installation is
        cx.observe(&stores(cx).components.clone(), |_, _, cx| cx.notify()).detach();
        // A window that is still open, or a login that nobody uses, goes with the dialog
        cx.on_release(|this, cx| {
            if !this.channels.is_empty() || (this.busy && this.is_googles()) {
                let cancelled = stores(cx).api.profiles(ProfileRequest::CancelGoogle);
                cx.spawn(async move |cx| {
                    let answer = cancelled.await;
                    if let Some(note) = answer.as_ref().ok().and_then(|answer| answer["note"].as_str()) {
                        cx.update(|cx| toast(note.to_owned(), cx));
                    }
                })
                .detach();
            }
        })
        .detach();
        let (kind, is_key, channels, channel, readable, busy, problem) = Default::default();
        Self { form, name, color, kind, address, user, secret, is_key, channels, channel, readable, old, new, again, busy, problem }
    }

    fn is_googles(&self) -> bool {
        matches!(self.form, Form::SignInAgain) || (matches!(self.form, Form::Add) && self.kind == ProfileKind::Google)
    }
    /// Google's window comes first, and everything else after it.
    fn needs_window(&self) -> bool {
        self.is_googles() && self.channels.is_empty()
    }
    fn choose_channel(&mut self, channel: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.channel = channel;
        let name = self.channels.get(channel).map(|channel| channel.name.clone()).unwrap_or_default();
        self.name.update(cx, |input, cx| input.set_value(name, window, cx));
        cx.notify();
    }
    /// Whatever was allowed was about another login.
    fn ask_again(&mut self, cx: &mut Context<Self>) {
        (self.readable, self.problem) = (false, None);
        cx.notify();
    }
    /// A login that is kept needs a key, and that needs a place.
    fn needs_pin(&self, cx: &App) -> bool {
        matches!(self.form, Form::Add) && self.kind != ProfileKind::Local && !stores(cx).profiles.read(cx).has_keyring()
    }
    fn login(&self, cx: &App) -> Result<NewLogin, String> {
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let user = if self.is_key { String::new() } else { text(&self.user).trim().to_owned() };
        let login = NewLogin { address: text(&self.address).trim().to_owned(), user, secret: Pin(text(&self.secret)), is_key: self.is_key };
        let missing = match () {
            () if login.address.is_empty() => "Enter the address of your server.",
            () if login.user.is_empty() && !self.is_key => "Enter your user name.",
            () if login.secret.0.is_empty() && self.is_key => "Enter your API key.",
            () if login.secret.0.is_empty() => "Enter your password.",
            () => return Ok(login),
        };
        Err(missing.into())
    }

    /// What to ask for, or what is missing.
    fn request(&self, cx: &App) -> Result<ProfileRequest, String> {
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let pin = |input| Some(Pin(text(input)));
        let name = text(&self.name).trim().to_owned();
        let new_pin = || match text(&self.new) {
            new if new.chars().count() < SHORTEST_PIN => Err(format!("Use at least {SHORTEST_PIN} digits or letters for the PIN.")),
            new if new != text(&self.again) => Err("The two PINs are different.".into()),
            new => Ok(Some(Pin(new))),
        };
        Ok(match &self.form {
            Form::SignInAgain => ProfileRequest::OpenGoogleAgain,
            Form::Add if self.needs_window() => ProfileRequest::OpenGoogle,
            Form::Add | Form::Edit(_) if name.is_empty() => return Err("Enter a name.".into()),
            Form::Add if self.kind == ProfileKind::Local => ProfileRequest::Create { name, color: self.color },
            Form::Add if self.kind == ProfileKind::Google => {
                let pin = if self.needs_pin(cx) { new_pin()? } else { None };
                ProfileRequest::ConnectGoogle { channel: self.channel, name, color: self.color, pin }
            }
            Form::Add => {
                let login = self.login(cx)?;
                let pin = if self.needs_pin(cx) { new_pin()? } else { None };
                ProfileRequest::Connect { name, color: self.color, login, pin, anyway: self.readable }
            }
            Form::SignIn => ProfileRequest::SignIn { login: self.login(cx)?, anyway: self.readable },
            Form::RateDislikes(_) => return Err("This is a setting.".into()),
            Form::Edit(profile) => ProfileRequest::Change { id: profile.id.clone(), name, color: self.color },
            Form::SetPin(profile) => ProfileRequest::SetPin { old: pin(&self.old).filter(|_| profile.has_pin), new: new_pin()? },
            Form::RemovePin => ProfileRequest::SetPin { old: pin(&self.old), new: None },
            Form::Delete(profile) => ProfileRequest::Delete(profile.id.clone()),
        })
    }
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        cx.notify();
        if let Form::RateDislikes(_) = self.form {
            send(Command::Prefer(Preference::DislikesAsStar(true)), cx);
            window.close_dialog(cx);
            // Which shows how far it is
            return settings::open_profiles(window, cx);
        }
        let request = match self.request(cx) {
            Ok(request) => request,
            Err(problem) => return self.problem = Some(problem.into()),
        };
        self.busy = true;
        self.problem = None;
        let answer = stores(cx).api.profiles(request);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(answer) if answer["readable"] == true => this.readable = true,
                    Ok(answer) if answer["cancelled"] == true => {}
                    Ok(answer) if answer["channels"].is_array() => {
                        this.channels = serde_json::from_value(answer["channels"].clone()).unwrap_or_default();
                        this.choose_channel(0, window, cx);
                    }
                    Ok(answer) => {
                        // It is a profile's now
                        this.channels.clear();
                        if let Some(note) = answer["note"].as_str() {
                            toast(note.to_owned(), cx);
                        }
                        window.close_dialog(cx);
                    }
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn field(&self, name: &'static str, input: &Entity<InputState>, cx: &App) -> Div {
        let theme = cx.theme();
        let input = Input::new(input).aria_label(name).text_color(theme.foreground).disabled(self.busy);
        div().flex().flex_col().gap_2().mt_4().text_sm().text_color(theme.muted_foreground).child(name).child(input)
    }
    fn choice<T: Copy + PartialEq + 'static, const N: usize>(
        &self,
        id: &'static str,
        chosen: T,
        choices: [(T, &'static str); N],
        choose: fn(&mut Self, T),
        cx: &mut Context<Self>,
    ) -> RadioGroup {
        let this = cx.weak_entity();
        let labels = choices.map(|(_, label)| Radio::new(label).label(label));
        let group =
            RadioGroup::horizontal(id).gap_x_6().children(labels).selected_index(choices.iter().position(|(choice, _)| *choice == chosen));
        group.disabled(self.busy).on_change(move |at, _, cx| {
            let choice = choices[*at].0;
            // The dialog may be gone
            let _ = this.update(cx, |this, cx| {
                choose(this, choice);
                this.ask_again(cx);
            });
        })
    }
    /// The channels of a login, if there is a choice.
    fn channels(&self, cx: &mut Context<Self>) -> Option<Div> {
        let this = cx.weak_entity();
        let radios = self.channels.iter().enumerate().map(|(at, channel)| {
            let handle = Some(&channel.handle).filter(|handle| !handle.is_empty());
            Radio::new(at).label(handle.map_or(channel.name.clone(), |handle| format!("{} ({handle})", channel.name)))
        });
        let group = RadioGroup::vertical("channel").gap_3().children(radios).selected_index(Some(self.channel)).disabled(self.busy);
        let group = group.on_change(move |at, window, cx| {
            // The dialog may be gone
            let _ = this.update(cx, |this, cx| this.choose_channel(*at, window, cx));
        });
        let quiet = cx.theme().muted_foreground;
        let label = div().text_sm().text_color(quiet).child("Channel");
        (self.channels.len() > 1).then(|| div().flex().flex_col().gap_3().mt_4().child(label).child(group))
    }
    /// What the listener has to know before, or while Google's window is there.
    fn about_window(&self, cx: &App) -> Div {
        let theme = cx.theme();
        let text = |text: String| div().mt_3().text_sm().line_height(relative(1.5)).text_color(theme.muted_foreground).child(text);
        if !self.busy {
            return text(
                "Google’s own page opens in a window, and Avocado never sees your password. Avocado isn’t made or approved by Google, \
                 which might object to your account being used with it."
                    .into(),
            );
        }
        let components = &stores(cx).components.read(cx).state().components;
        let download = components.iter().find_map(|component| match component.state {
            ComponentState::Downloading(percent) => Some((component.name.clone(), percent)),
            _ => None,
        });
        match download {
            Some((name, percent)) => {
                let label = format!("Downloading {name} for the sign-in window, {percent}%. This happens once.");
                let bar = Progress::new("download").accessibility_label(label.clone()).h(px(4.)).mt_3().value(f32::from(percent));
                text(label).child(bar)
            }
            None => text("Continue in the window that opens.".into()),
        }
    }
    /// Where the server is, and who the listener is there.
    fn login_fields(&self, cx: &mut Context<Self>) -> Div {
        let kinds = [(false, "User name and password"), (true, "API key")];
        let how = self.choice("login-kind", self.is_key, kinds, |this, is_key| this.is_key = is_key, cx);
        let who = if self.is_key {
            self.field("API key", &self.secret, cx)
        } else {
            let half = |field: Div| field.flex_1().min_w_0();
            let user = half(self.field("User name", &self.user, cx));
            div().flex().gap_4().child(user).child(half(self.field("Password", &self.secret, cx)))
        };
        div().child(self.field("Server address", &self.address, cx)).child(div().mt_4().child(how)).child(who)
    }
    fn colors(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let choices = Color::ALL.map(|color| {
            let chosen = color == self.color;
            div()
                .id(SharedString::from(format!("{color:?}")))
                .test_support()
                .flex()
                .items_center()
                .justify_center()
                .size_8()
                .rounded_full()
                .bg(color_of(color))
                .text_color(theme.foreground)
                .border_2()
                .border_color(gpui_kit::transparent_black())
                .tab_index(0)
                .role(Role::RadioButton)
                .aria_label(format!("{color:?}"))
                .aria_selected(chosen)
                .hover(|s| s.opacity(0.85))
                .focus_visible(|s| s.border_color(theme.ring))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.color = color;
                    cx.notify();
                }))
                .when(chosen, |this| this.child(icon("CHECK", 18.)))
        });
        let row = div().flex().gap_3().children(choices);
        div().flex().flex_col().gap_2().mt_4().text_sm().text_color(theme.muted_foreground).child("Color").child(row)
    }
}

impl Render for Content {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = |text: &'static str| div().line_height(relative(1.5)).child(text);
        let (body, confirm) = match &self.form {
            Form::Add => {
                let is_server = self.kind == ProfileKind::Subsonic;
                let quiet = cx.theme().muted_foreground;
                let kinds = [
                    (ProfileKind::Local, "YouTube Music"),
                    (ProfileKind::Google, "Google account"),
                    (ProfileKind::Subsonic, "Your music server"),
                ];
                let kind = self.choice("profile-kind", self.kind, kinds, |this, kind| this.kind = kind, cx);
                let about = match self.kind {
                    ProfileKind::Local => "Music from YouTube, with a library that is kept on this computer. It starts empty.",
                    ProfileKind::Google => "Music from YouTube, with the library, Home page and history of your account.",
                    ProfileKind::Subsonic => "Music and library from a server that speaks OpenSubsonic, such as Navidrome or Gonic.",
                };
                if self.needs_window() {
                    let about = text(about).mt_3().text_sm().text_color(quiet);
                    let body = div().child(heading("Add profile")).child(kind).child(about).child(self.about_window(cx));
                    return self.finish(body, "Sign in with Google…", cx);
                }
                let kind = self.channels.is_empty().then_some(kind);
                let body = div()
                    .child(heading("Add profile"))
                    .children(kind)
                    .when(self.channels.is_empty(), |this| this.child(text(about).mt_3().text_sm().text_color(quiet)))
                    .children(self.channels(cx))
                    .child(self.field("Name", &self.name, cx))
                    .when(is_server, |this| this.child(self.login_fields(cx)))
                    .when(self.needs_pin(cx), |this| {
                        let half = |field: Div| field.flex_1().min_w_0();
                        let new = half(self.field("New PIN", &self.new, cx));
                        let again = half(self.field("Repeat new PIN", &self.again, cx));
                        let why = "Your login is encrypted. No keyring was found on this system to keep the key, so a PIN is needed. \
                            There’s no way to reset it.";
                        this.child(div().flex().gap_4().child(new).child(again)).child(text(why).mt_2().text_xs().text_color(quiet))
                    })
                    .child(self.colors(cx));
                (body, "Add")
            }
            Form::SignIn => {
                let about = text("To the same account as before. This replaces the login that is kept.");
                (div().child(heading("Change login")).child(about).child(self.login_fields(cx)), "Sign in")
            }
            Form::SignInAgain => {
                let about = text("To the same account as before. Your settings and queue stay as they are.");
                (div().child(heading("Sign in again")).child(about).child(self.about_window(cx)), "Sign in with Google…")
            }
            Form::RateDislikes(count) => {
                let songs = if *count == 1 { "1 disliked song".into() } else { format!("{count} disliked songs") };
                let about = format!("{songs} will be rated 1 star on your server. Other ratings they have there are replaced.");
                let about = div().line_height(relative(1.5)).child(about);
                (div().child(heading("Use 1 star for dislikes?")).child(about), "Rate songs")
            }
            Form::Edit(_) => {
                (div().child(heading("Edit profile")).child(self.field("Name", &self.name, cx)).child(self.colors(cx)), "Save")
            }
            Form::SetPin(profile) => {
                let (title, confirm) = if profile.has_pin { ("Change PIN", "Change") } else { ("Set a PIN", "Set PIN") };
                let warning = "There’s no way to reset this PIN. If you forget it, everything in this profile is lost.";
                let body = div()
                    .child(heading(title))
                    .child(text(warning))
                    .when(profile.has_pin, |this| this.child(self.field("Current PIN", &self.old, cx)))
                    .child(self.field("New PIN", &self.new, cx))
                    .child(self.field("Repeat new PIN", &self.again, cx));
                (body, confirm)
            }
            Form::RemovePin => {
                let about = text("Anyone who uses this computer can then open this profile.");
                (div().child(heading("Remove PIN")).child(about).child(self.field("Current PIN", &self.old, cx)), "Remove")
            }
            Form::Delete(profile) => {
                let about = text(match profile.kind {
                    ProfileKind::Local => "Its likes, playlists, subscriptions, history and settings are lost for good.",
                    ProfileKind::Google => {
                        "This signs you out. Your library and history stay on YouTube Music. The queue and settings are lost for good."
                    }
                    ProfileKind::Subsonic => {
                        "Your server keeps everything it has. Dislikes, history and settings are only here, and are lost for good."
                    }
                });
                (div().child(heading(format!("Delete “{}”?", profile.name))).child(about), "Delete")
            }
        };
        self.finish(body, confirm, cx)
    }
}
impl Content {
    /// With what went wrong, and the buttons.
    fn finish(&self, body: Div, confirm: &'static str, cx: &mut Context<Self>) -> Div {
        let problem = self.problem.clone().map(|problem| {
            div()
                .id("problem")
                .test_support()
                .role(Role::Alert)
                .aria_label(problem.clone())
                .mt_4()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(problem)
        });
        let warning = self.readable.then(|| {
            let what = if self.is_key { "API key" } else { "password" };
            let warning = format!("The connection to this server isn’t encrypted. Others in the network could read your {what}.");
            let theme = cx.theme();
            div()
                .id("readable")
                .test_support()
                .role(Role::Alert)
                .aria_label(warning.clone())
                .mt_4()
                .text_sm()
                .text_color(theme.warning)
                .child(warning)
        });
        let confirm = if self.readable { "Send anyway" } else { confirm };
        let look = if matches!(self.form, Form::Delete(_)) { Pill::Danger } else { Pill::Solid };
        let confirm = disabled(text_pill("confirm", look, confirm, cx), self.busy);
        let confirm = confirm.on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx)));
        body.children(problem).children(warning).child(actions().child(close("Cancel", cx)).child(confirm))
    }
}

/// Dislikes as ratings on the server. Says first what that does, unless there is nothing to rate.
pub fn rate_dislikes(on: bool, window: &mut Window, cx: &mut App) {
    if !on {
        return send(Command::Prefer(Preference::DislikesAsStar(false)), cx);
    }
    let count = stores(cx).api.profiles(ProfileRequest::CountDislikes);
    let window = window.window_handle();
    cx.spawn(async move |cx| {
        let count = count.await.ok().and_then(|answer| usize::try_from(answer["count"].as_u64()?).ok());
        // The window may be gone
        let _ = window.update(cx, |_, window, cx| match count {
            Some(0) => send(Command::Prefer(Preference::DislikesAsStar(true)), cx),
            Some(count) => open(Form::RateDislikes(count), window, cx),
            None => toast("That didn’t work.", cx),
        });
    })
    .detach();
}

/// Asks where to, and writes the library of the current profile there.
pub fn export(cx: &mut App) {
    let Some(name) = stores(cx).profiles.read(cx).current().map(|profile| profile.name.clone()) else { return };
    let name: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let chosen = cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), Some(&format!("{name}.avocado.json")));
    let api = stores(cx).api.clone();
    cx.spawn(async move |cx| {
        let work = async {
            let Some(file) = chosen.await?? else { return Ok(None) };
            let library = api.profiles(ProfileRequest::Export).await?;
            let writing = cx.background_spawn(async move {
                fs::write(&file, serde_json::to_vec(&library)?).context("The file could not be written")?;
                anyhow::Ok(())
            });
            writing.await.map(Some)
        };
        let said = match work.await {
            Ok(None) => return,
            Ok(Some(())) => "Library exported".into(),
            Err(error) => explain(&error),
        };
        cx.update(|cx| toast(said, cx));
    })
    .detach();
}
/// Asks for a file, and opens what is in it as a new profile.
pub fn import(cx: &mut App) {
    let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Import".into()) };
    let chosen = cx.prompt_for_paths(options);
    let api = stores(cx).api.clone();
    cx.spawn(async move |cx| {
        let work = async {
            let Some(file) = chosen.await??.and_then(|files| files.into_iter().next()) else { return Ok(false) };
            let library = cx.background_spawn(async move { read(file) }).await?;
            api.profiles(ProfileRequest::Import(library)).await?;
            anyhow::Ok(true)
        };
        let said = match work.await {
            Ok(false) => return,
            Ok(true) => "Library imported as a new profile".into(),
            Err(error) => explain(&error),
        };
        cx.update(|cx| toast(said, cx));
    })
    .detach();
}
fn read(file: PathBuf) -> Result<Value> {
    let bytes = fs::read(file).context("The file could not be read")?;
    serde_json::from_slice(&bytes).map_err(|_| anyhow!("This file isn’t a library that Avocado exported."))
}
fn explain(error: &anyhow::Error) -> SharedString {
    tracing::warn!("{error:#}");
    error.to_string().into()
}

/// Under a large picture.
pub fn name_of(profile: &Profile) -> Div {
    div().display(24.).truncate().child(profile.name.clone())
}
