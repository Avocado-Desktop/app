//! Who listens: their pictures, the menu in the top bar, and the forms that change them.
use std::{fs, path::PathBuf};

use anyhow::{Context as _, Result, anyhow};
use avocado_daemon::protocol::{Color, Pin, Profile, ProfileRequest, SHORTEST_PIN};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, Role, SharedString, StatefulInteractiveElement, Styled, Window,
    base::TestSupportExt,
    component::{
        ActiveTheme, WindowExt,
        input::{Input, InputState},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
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
    assets::icon,
    state::{request, stores, toast},
    theme::{Typography, color_of, u},
};

/// A disc with the first letter of the name.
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
        .child(letter)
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
}
pub fn open(form: Form, window: &mut Window, cx: &mut App) {
    let content = cx.new(|cx| Content::new(form, window, cx));
    show(content, Content::confirm, window, cx);
}

struct Content {
    form: Form,
    name: Entity<InputState>,
    color: Color,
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
        let mut secret = || cx.new(|cx| InputState::new(window, cx).masked(true));
        let (old, new, again) = (secret(), secret(), secret());
        let first = match &form {
            Form::Add | Form::Edit(_) => Some(&name),
            Form::SetPin(profile) if !profile.has_pin => Some(&new),
            Form::SetPin(_) | Form::RemovePin => Some(&old),
            Form::Delete(_) => None,
        };
        if let Some(first) = first.cloned() {
            // The dialog takes the focus when it opens
            window.defer(cx, move |window, cx| first.update(cx, |input, cx| input.focus(window, cx)));
        }
        Self { form, name, color, old, new, again, busy: false, problem: None }
    }

    /// What to ask for, or what is missing.
    fn request(&self, cx: &App) -> Result<ProfileRequest, String> {
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let pin = |input| Some(Pin(text(input)));
        let name = text(&self.name).trim().to_owned();
        Ok(match &self.form {
            Form::Add | Form::Edit(_) if name.is_empty() => return Err("Enter a name.".into()),
            Form::Add => ProfileRequest::Create { name, color: self.color },
            Form::Edit(profile) => ProfileRequest::Change { id: profile.id.clone(), name, color: self.color },
            Form::SetPin(_) if text(&self.new).chars().count() < SHORTEST_PIN => {
                return Err(format!("Use at least {SHORTEST_PIN} digits or letters."));
            }
            Form::SetPin(_) if text(&self.new) != text(&self.again) => return Err("The two PINs are different.".into()),
            Form::SetPin(profile) => ProfileRequest::SetPin { old: pin(&self.old).filter(|_| profile.has_pin), new: pin(&self.new) },
            Form::RemovePin => ProfileRequest::SetPin { old: pin(&self.old), new: None },
            Form::Delete(profile) => ProfileRequest::Delete(profile.id.clone()),
        })
    }
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        cx.notify();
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
                    Ok(_) => window.close_dialog(cx),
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
                let about = text("It starts empty, with its own library, queue and settings.");
                let fields = div().child(heading("Add profile")).child(about).child(self.field("Name", &self.name, cx));
                (fields.child(self.colors(cx)), "Add")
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
                let about = text("Its likes, playlists, subscriptions, history and settings are lost for good.");
                (div().child(heading(format!("Delete “{}”?", profile.name))).child(about), "Delete")
            }
        };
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
        let look = if matches!(self.form, Form::Delete(_)) { Pill::Danger } else { Pill::Solid };
        let confirm = disabled(text_pill("confirm", look, confirm, cx), self.busy);
        let confirm = confirm.on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx)));
        body.children(problem).child(actions().child(close("Cancel", cx)).child(confirm))
    }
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
