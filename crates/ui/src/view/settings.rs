//! The Settings dialog: sections on the left, and the settings of one on the right, or those that match a search.
use std::time::{Duration, SystemTime};

use avocado_daemon::{
    instance::Paths,
    protocol::{
        Command, Component, ComponentState, ComponentsCommand, LONGEST_CROSSFADE, PackageCommand, PackageState, Preference, ProfileKind,
        ProfileRequest, Storage, TaskKind,
    },
};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext, ClipboardItem, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Pixels, Render, Role, SharedString, StatefulInteractiveElement, Styled, Window,
    component::{
        ActiveTheme, Disableable, IndexPath, WindowExt,
        input::{Input, InputEvent, InputState},
        menu::DropdownMenu,
        progress::Progress,
        select::{Select, SelectEvent, SelectState},
        switch::Switch,
    },
    div, img,
    prelude::FluentBuilder,
    px,
};

use super::{
    dialogs::{self, Dialog},
    guide::entry_row,
    menu::menu_item,
    parts::{Pill, Round, disabled, nothing_here, round, text_pill},
    profiles::{self, Form, avatar},
    tasks,
};
use crate::{
    actions::send,
    assets::{find_icon, icon},
    state::{START_PAGES, page_name, request, stores, toast},
    theme::{Typography, u},
};

const WIDTH: f32 = 880.;
const HEIGHT: f32 = 600.;
/// Around the dialog in a small window.
const MARGIN: f32 = 16.;
/// In megabytes, and 0 for none.
const CACHE_LIMITS: [u32; 7] = [250, 500, 1000, 2000, 5000, 10_000, 0];
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn height(window: &Window) -> Pixels {
    px(HEIGHT).min(window.viewport_size().height - px(2. * MARGIN))
}
pub fn open(window: &mut Window, cx: &mut App) {
    open_at(Section::General, window, cx);
}
pub fn open_profiles(window: &mut Window, cx: &mut App) {
    open_at(Section::Profiles, window, cx);
}
fn open_at(section: Section, window: &mut Window, cx: &mut App) {
    window.close_all_dialogs(cx);
    let settings = cx.new(|cx| Settings::new(section, window, cx));
    window.open_dialog(cx, move |frame, window, cx| {
        let room = window.viewport_size();
        frame
            .w(px(WIDTH))
            .max_w(room.width - px(2. * MARGIN))
            .h(height(window))
            .centered()
            .p_0()
            .bg(cx.theme().status_bar)
            .close_button(false)
            .overlay_closable(true)
            // Everything takes effect at once, so there is nothing to confirm
            .on_ok(|_, _, _| false)
            .child(settings.clone())
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Playback,
    Scrobbling,
    Profiles,
    Components,
    Storage,
    Tasks,
    About,
}
impl Section {
    const ALL: [Self; 8] =
        [Self::General, Self::Playback, Self::Scrobbling, Self::Profiles, Self::Components, Self::Storage, Self::Tasks, Self::About];

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Playback => "Playback",
            Self::Scrobbling => "Scrobbling",
            Self::Profiles => "Profiles",
            Self::Components => "Components",
            Self::Storage => "Storage",
            Self::Tasks => "Background tasks",
            Self::About => "About",
        }
    }
    fn about(self) -> &'static str {
        match self {
            Self::General => "Startup and the background",
            Self::Playback => "Sound, video and the queue",
            Self::Scrobbling => "Who hears what you play",
            Self::Profiles => "Each has its own library, queue and settings",
            Self::Components => "Small programs that find songs on YouTube, and follow its changes",
            Self::Storage => "What Avocado keeps on this computer",
            Self::Tasks => "What is going on, and what became of it",
            Self::About => "Version, updates and details",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Self::General => "SETTINGS",
            Self::Playback => "VOLUME_UP",
            Self::Scrobbling => "TRENDING_UP",
            Self::Profiles => "ARTIST",
            Self::Components => "COMPONENT",
            Self::Storage => "STORAGE",
            Self::Tasks => "SORT",
            Self::About => "INFO_OUTLINE",
        }
    }
}

/// A row of a card. Rows of the same group that follow each other share one.
struct Entry {
    section: Section,
    group: &'static str,
    /// Before the text.
    picture: Option<AnyElement>,
    name: SharedString,
    about: SharedString,
    control: Option<AnyElement>,
    /// Below the text.
    more: Vec<AnyElement>,
}
impl Entry {
    fn matches(&self, query: &str) -> bool {
        [&self.name, &self.about, &self.group.into()].iter().any(|text| text.to_lowercase().contains(query))
    }
}

struct Settings {
    section: Section,
    search: Entity<InputState>,
    start: Entity<SelectState<Vec<&'static str>>>,
    crossfade: Entity<SelectState<Vec<SharedString>>>,
    limit: Entity<SelectState<Vec<SharedString>>>,
    /// Megabytes, as of the last measurement.
    limited_to: u32,
    /// None until it was measured, or why it couldn't be.
    storage: Option<Result<Storage, SharedString>>,
    /// The cache is being cleared.
    clearing: bool,
}
impl Settings {
    fn new(section: Section, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let stores = stores(cx).clone();
        cx.observe(&stores.components, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.package, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.player, |this, player, cx| {
            if player.read(cx).preferences().cache_limit != this.limited_to {
                this.measure(cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe(&stores.profiles, |_, _, cx| cx.notify()).detach();
        cx.observe(&stores.tasks, |_, _, cx| cx.notify()).detach();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        cx.subscribe(&search, |_, _, event, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        })
        .detach();
        let chosen = stores.player.read(cx).preferences().start;
        let at = START_PAGES.iter().position(|page| *page == chosen).map(IndexPath::new);
        let start = cx.new(|cx| SelectState::new(START_PAGES.map(page_name).to_vec(), at, window, cx));
        cx.subscribe(&start, |_, _, event, cx| {
            let SelectEvent::Confirm(name) = event;
            if let Some(page) = START_PAGES.into_iter().find(|page| Some(page_name(*page)) == *name) {
                send(Command::Prefer(Preference::Start(page)), cx);
            }
        })
        .detach();
        let lengths: Vec<u8> = (0..=LONGEST_CROSSFADE).step_by(2).collect();
        let chosen = stores.player.read(cx).preferences().crossfade;
        let at = lengths.iter().position(|seconds| *seconds == chosen).map(IndexPath::new);
        let names = lengths.iter().map(|seconds| crossfade_name(*seconds)).collect();
        let crossfade = cx.new(|cx| SelectState::new(names, at, window, cx));
        cx.subscribe(&crossfade, move |_, _, event, cx| {
            let SelectEvent::Confirm(name) = event;
            if let Some(seconds) = lengths.iter().find(|seconds| Some(crossfade_name(**seconds)) == *name) {
                send(Command::Prefer(Preference::Crossfade(*seconds)), cx);
            }
        })
        .detach();
        let limited_to = stores.player.read(cx).preferences().cache_limit;
        let mut limits = CACHE_LIMITS.to_vec();
        if !limits.contains(&limited_to) {
            limits.insert(0, limited_to);
        }
        let at = limits.iter().position(|limit| *limit == limited_to).map(IndexPath::new);
        let names = limits.iter().map(|limit| limit_name(*limit)).collect();
        let limit = cx.new(|cx| SelectState::new(names, at, window, cx));
        cx.subscribe(&limit, move |_, _, event, cx| {
            let SelectEvent::Confirm(name) = event;
            if let Some(limit) = limits.iter().find(|limit| Some(limit_name(**limit)) == *name) {
                send(Command::Prefer(Preference::CacheLimit(*limit)), cx);
            }
        })
        .detach();
        let mut this = Self { section, search, start, crossfade, limit, limited_to, storage: None, clearing: false };
        this.measure(cx);
        this
    }
    fn measure(&mut self, cx: &mut Context<Self>) {
        self.limited_to = stores(cx).player.read(cx).preferences().cache_limit;
        let storage = stores(cx).api.storage();
        self.receive(storage, cx);
    }
    fn clear_cache(&mut self, cx: &mut Context<Self>) {
        self.clearing = true;
        let storage = stores(cx).api.clear_cache();
        self.receive(storage, cx);
        cx.notify();
    }
    fn receive(&mut self, storage: impl Future<Output = anyhow::Result<Storage>> + 'static, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let storage = storage.await.map_err(|error| error.to_string().into());
            // Fails when the settings were closed
            let _ = this.update(cx, |this, cx| {
                (this.storage, this.clearing) = (Some(storage), false);
                cx.notify();
            });
        })
        .detach();
    }
    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }
    fn go(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.section = section;
        if section == Section::Storage {
            self.measure(cx);
        }
        self.search.update(cx, |search, cx| search.set_value("", window, cx));
        cx.notify();
    }

    /// All of them, in the order of the sections.
    fn entries(&self, cx: &Context<Self>) -> Vec<Entry> {
        let player = stores(cx).player.read(cx);
        let chosen = player.preferences();
        let switch = |section, group, name: &'static str, about: &'static str, on, command: fn(bool) -> Command| Entry {
            section,
            group,
            picture: None,
            name: name.into(),
            about: about.into(),
            control: Some(toggle(name, on, command)),
            more: vec![],
        };
        let start = Select::new(&self.start).accessibility_label("Starting page").w(px(160.));
        let crossfade = Select::new(&self.crossfade).accessibility_label("Crossfade").w(px(160.));
        let mut entries = vec![
            switch(
                Section::General,
                "Startup",
                "Resume the last queue",
                "Brings back the queue you left, paused where you were.",
                chosen.resume,
                |on| Command::Prefer(Preference::Resume(on)),
            ),
            Entry {
                section: Section::General,
                group: "Startup",
                picture: None,
                name: "Starting page".into(),
                about: "Shown when Avocado starts. From the tray, you return to where you were.".into(),
                control: Some(div().w(px(160.)).child(start).into_any_element()),
                more: vec![],
            },
            switch(
                Section::General,
                "Background",
                "Keep playing when the window closes",
                "Avocado stays in the tray. When this is off, closing the window quits it.",
                chosen.keep_playing,
                |on| Command::Prefer(Preference::KeepPlaying(on)),
            ),
            switch(Section::General, "Background", "Song notifications", "Shows a notification when a song starts.", chosen.notify, |on| {
                Command::Prefer(Preference::Notify(on))
            }),
            switch(
                Section::Playback,
                "Sound",
                "Even out loudness",
                "Turns loud songs down, so that all play about equally loud.",
                chosen.even_loudness,
                |on| Command::Prefer(Preference::EvenLoudness(on)),
            ),
            Entry {
                section: Section::Playback,
                group: "Sound",
                picture: None,
                name: "Crossfade".into(),
                about: "Fades the end of a song into the start of the next. Skipping stays instant.".into(),
                control: Some(div().w(px(160.)).child(crossfade).into_any_element()),
                more: vec![],
            },
            switch(
                Section::Playback,
                "Queue",
                "Autoplay",
                "Adds similar songs when the queue comes to its end.",
                player.status().autoplay,
                Command::SetAutoplay,
            ),
        ];
        // A music server has none
        if stores(cx).profiles.read(cx).current().is_none_or(|profile| profile.kind != ProfileKind::Subsonic) {
            let about = "Songs that have a video start with it instead of the cover. Uses more data.";
            let command = |on| Command::Prefer(Preference::Video(on));
            let at = entries.iter().position(|entry| entry.group == "Queue").unwrap_or(entries.len());
            entries.insert(at, switch(Section::Playback, "Video", "Prefer video playback", about, chosen.video, command));
        }
        for entry in package(cx) {
            // At the end of its group, or of the section
            let last = entries.iter().rposition(|it| it.section == entry.section && it.group == entry.group);
            let last = last.or_else(|| entries.iter().rposition(|it| it.section == entry.section));
            entries.insert(last.map_or(0, |last| last + 1), entry);
        }
        entries.extend(scrobbling(cx));
        entries.extend(profiles(cx));
        entries.extend(components(cx));
        entries.extend(self.storage(cx));
        entries
    }
    fn storage(&self, cx: &Context<Self>) -> Vec<Entry> {
        let theme = cx.theme();
        let entry = |group, name: &'static str, about: SharedString, control, more| Entry {
            section: Section::Storage,
            group,
            picture: None,
            name: name.into(),
            about,
            control: Some(control),
            more,
        };
        let known = self.storage.as_ref().and_then(|storage| storage.as_ref().ok());
        let takes = |bytes: fn(&Storage) -> u64| {
            let text = known.map_or_else(|| "–".into(), |storage| size(bytes(storage)));
            div().text_sm().text_color(theme.muted_foreground).child(text).into_any_element()
        };
        let parts = stores(cx).components.read(cx).state().components.iter().filter_map(|component| component.size).sum();
        let kept = match known.map(|storage| storage.files) {
            None | Some(0) => "What you play is kept here, so that it starts at once the next time.".into(),
            Some(1) => "1 file. What you played starts at once the next time.".into(),
            Some(files) => format!("{files} files. What you played starts at once the next time."),
        };
        let problem = self.storage.as_ref().and_then(|storage| storage.as_ref().err());
        let problem = problem.map(|problem| failure(problem.to_string(), cx).into_any_element()).into_iter().collect();
        let limit = Select::new(&self.limit).accessibility_label("Cache limit").w(px(160.));
        let clear = text_pill("clear", Pill::Outline, "Clear", cx).accessibility_label("Clear cache");
        let clear = clear.on_click(cx.listener(|this, _, _, cx| this.clear_cache(cx)));
        let nothing = known.is_none_or(|storage| storage.files == 0);
        vec![
            entry("In use", "Songs and videos", kept.into(), takes(|storage| storage.cache_bytes), problem),
            entry(
                "In use",
                "Pages and details",
                "What is known of songs, albums and playlists. Opens them faster.".into(),
                takes(|storage| storage.page_bytes),
                vec![],
            ),
            entry("In use", "Profiles", "Libraries, history and settings.".into(), takes(|storage| storage.profile_bytes), vec![]),
            entry(
                "In use",
                "Components",
                "The programs that find songs.".into(),
                div().text_sm().text_color(theme.muted_foreground).child(size(parts)).into_any_element(),
                vec![],
            ),
            entry(
                "Cache",
                "Cache limit",
                "When it’s reached, what you haven’t played for longest makes room.".into(),
                div().w(px(160.)).child(limit).into_any_element(),
                vec![],
            ),
            entry(
                "Cache",
                "Clear cache",
                "All songs and videos but the current one. They’re downloaded again when you play them.".into(),
                disabled(clear, nothing || self.clearing).into_any_element(),
                vec![],
            ),
        ]
    }

    fn sidebar(&self, searching: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let failed = stores(cx).components.read(cx).state().components.iter();
        let failed = failed.filter(|component| matches!(component.state, ComponentState::Failed(_))).count();
        let search = div()
            .flex()
            .items_center()
            .gap_2()
            .h_10()
            .px_3()
            .rounded(theme.radius_lg)
            .bg(theme.secondary)
            .child(icon("SEARCH", 20.).text_color(theme.muted_foreground))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.search).text_sm().appearance(false).bordered(false).aria_label("Search settings")),
            );
        let sections = Section::ALL.map(|section| {
            let current = !searching && section == self.section;
            let picture = find_icon(section.icon(), 20.).map(IntoElement::into_any_element);
            entry_row(section.name().into(), picture, section.name().into(), false, current, cx)
                .gap_4()
                .h_10()
                .px_3()
                .text_sm()
                .role(Role::Tab)
                .aria_selected(current)
                .on_click(cx.listener(move |this, _, window, cx| this.go(section, window, cx)))
                .when(section == Section::Components && failed > 0, |this| {
                    this.child(div().flex_1()).child(div().flex_none().text_xs().text_color(theme.danger).child(format!("{failed} failed")))
                })
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(232.))
            .h_full()
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .p_4()
                    .child(div().px_1().display(24.).child("Settings"))
                    .child(search)
                    .child(div().id("sections").flex().flex_col().flex_1().min_h_0().gap_1().overflow_y_scroll().children(sections)),
            )
            .child(
                div()
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("Avocado {VERSION}")),
            )
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let query = self.query(cx);
        let searching = !query.is_empty();
        let (title, about) = if searching { ("Search results", "From all sections") } else { (self.section.name(), self.section.about()) };
        let mut entries = self.entries(cx);
        entries.retain(|entry| if searching { entry.matches(&query) } else { entry.section == self.section });
        let content = if !searching && self.section == Section::About {
            self::about(cards(entries, false, cx), cx)
        } else if !searching && self.section == Section::Tasks {
            tasks::lists(group, cx)
        } else if entries.is_empty() {
            vec![nothing_here("No settings match your search.", cx).into_any_element()]
        } else {
            cards(entries, searching, cx)
        };
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_4()
            .pl_6()
            .pr_4()
            .h(u(72.))
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                    .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(about)),
            )
            .child(round("close", "CLOSE", "Close settings", Round::of(36., 20.), cx).on_click(|_, window, cx| window.close_dialog(cx)));
        // Starts at its top again when something else is shown
        let place = if searching { "search" } else { self.section.name() };
        div().flex().w_full().h(height(window)).overflow_hidden().child(self.sidebar(searching, cx)).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(header)
                .child(div().id(place).flex().flex_col().flex_1().min_h_0().gap_5().px_6().py_5().overflow_y_scroll().children(content)),
        )
    }
}

fn crossfade_name(seconds: u8) -> SharedString {
    if seconds == 0 { "Off".into() } else { format!("{seconds} seconds").into() }
}
/// In megabytes.
fn limit_name(limit: u32) -> SharedString {
    if limit == 0 { "No limit".into() } else { size(u64::from(limit) * 1_000_000).into() }
}
fn size(bytes: u64) -> String {
    if bytes < 1_000_000_000 {
        return megabytes(bytes);
    }
    let gigabytes = format!("{:.1}", bytes as f64 / 1e9);
    format!("{} GB", gigabytes.trim_end_matches(".0"))
}
fn toggle(name: &'static str, on: bool, command: fn(bool) -> Command) -> AnyElement {
    Switch::new(name).checked(on).accessibility_label(name).on_change(move |on, _, cx| send(command(*on), cx)).into_any_element()
}

fn group(title: String, rows: Vec<Div>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let rows = rows.into_iter().enumerate();
    let rows = rows.map(|(index, row)| row.when(index > 0, |this| this.border_t_1().border_color(theme.border)));
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .child(div().px_1().text_xs().font_weight(FontWeight::MEDIUM).text_color(theme.muted_foreground).child(title))
        .child(div().flex().flex_col().rounded(theme.radius_lg).border_1().border_color(theme.border).children(rows))
        .into_any_element()
}
fn cards(entries: Vec<Entry>, with_section: bool, cx: &App) -> Vec<AnyElement> {
    let mut groups: Vec<(Section, &'static str, Vec<Div>)> = vec![];
    for entry in entries {
        let place = (entry.section, entry.group);
        if groups.last().is_none_or(|(section, name, _)| (*section, *name) != place) {
            groups.push((place.0, place.1, vec![]));
        }
        if let Some((.., rows)) = groups.last_mut() {
            rows.push(row(entry, cx));
        }
    }
    let title = |section: Section, name| match section.name() {
        section if with_section && section != name => format!("{section} • {name}"),
        _ => String::from(name),
    };
    groups.into_iter().map(|(section, name, rows)| group(title(section, name), rows, cx)).collect()
}
fn row(entry: Entry, cx: &App) -> Div {
    let text = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(entry.name))
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(entry.about))
        .children(entry.more);
    div()
        .flex()
        .items_center()
        .gap_4()
        .min_h(u(64.))
        .px_4()
        .py_3()
        .children(entry.picture)
        .child(text)
        .children(entry.control.map(|control| div().flex_none().child(control)))
}

// Scrobbling

fn scrobbling(cx: &App) -> Vec<Entry> {
    let entry = |group, name: String, about: &'static str, control| Entry {
        section: Section::Scrobbling,
        group,
        picture: None,
        name: name.into(),
        about: about.into(),
        control,
        more: vec![],
    };
    let stores = stores(cx);
    let profiles = stores.profiles.read(cx);
    if profiles.current().is_some_and(|profile| profile.kind == ProfileKind::Google) {
        let on = !profiles.is_signed_out();
        let control = Switch::new("history").checked(on).disabled(true).accessibility_label("YouTube Music").into_any_element();
        let about = if on {
            "Always on while you’re signed in. It shapes your Home page and history."
        } else {
            "Off while you’re signed out. What you hear is sent once you sign in again."
        };
        return vec![entry("Your account", "YouTube Music".into(), about, Some(control))];
    }
    match profiles.account() {
        Some(account) => {
            let on = stores.player.read(cx).preferences().scrobble;
            let control = toggle("Scrobble to your music server", on, |on| Command::Prefer(Preference::Scrobble(on)));
            let about = "Tells your server what is playing, and what you have heard. What you hear while it’s out of reach is sent later.";
            vec![entry("Your music server", account.into(), about, Some(control))]
        }
        None => {
            let about = "The history of this profile stays on this computer. A profile on a music server can tell that server.";
            vec![entry("This profile", "Nobody is told".into(), about, None)]
        }
    }
}

// Profiles

fn profiles(cx: &App) -> Vec<Entry> {
    let profiles = stores(cx).profiles.read(cx);
    let entry = |group, name: String, about: &'static str, control: AnyElement| Entry {
        section: Section::Profiles,
        group,
        picture: None,
        name: name.into(),
        about: about.into(),
        control: Some(control),
        more: vec![],
    };
    let only = profiles.all().len() == 1;
    let mut entries: Vec<_> = profiles
        .all()
        .iter()
        .map(|profile| {
            let current = profiles.is_current(profile);
            let id = |what| SharedString::from(format!("{} {what}", profile.id));
            let whose = profile.clone();
            let more = round(id("more"), "MORE_VERT", format!("More about {}", profile.name), Round::of(36., 20.), cx)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    let (edit, delete) = (whose.clone(), whose.clone());
                    let edit = menu_item("Edit…", Some("EDIT"))
                        .on_click(move |_, window, cx| profiles::open(Form::Edit(edit.clone()), window, cx));
                    let delete = menu_item("Delete…", Some("DELETE"))
                        .on_click(move |_, window, cx| profiles::open(Form::Delete(delete.clone()), window, cx));
                    // There always is one
                    menu.min_w(px(242.)).item(edit).when(!only, |menu| menu.item(delete))
                });
            let open = ProfileRequest::Open(profile.id.clone());
            let switch = (!current).then(|| {
                let name = format!("Switch to {}", profile.name);
                let switch = text_pill(id("switch"), Pill::Outline, "Switch", cx).accessibility_label(name);
                switch.on_click(move |_, _, cx| request(open.clone(), cx))
            });
            let about = match (current, profile.has_pin) {
                (true, true) if profile.kind == ProfileKind::Subsonic => "In use, on your music server, with a PIN",
                (true, false) if profile.kind == ProfileKind::Subsonic => "In use, on your music server",
                (true, true) if profile.kind == ProfileKind::Google => "In use, with your Google account and a PIN",
                (true, false) if profile.kind == ProfileKind::Google => "In use, with your Google account",
                (true, true) => "In use, with a PIN",
                (true, false) => "In use",
                (false, true) => "Needs its PIN",
                (false, false) => "Open to everyone at this computer",
            };
            let control = div().flex().items_center().gap_2().children(switch).child(more).into_any_element();
            let picture = Some(avatar(profile, 36., cx).into_any_element());
            Entry { picture, ..entry("Profiles", profile.name.clone(), about, control) }
        })
        .collect();
    let button = |id: &'static str, name, does: fn(&mut Window, &mut App)| {
        text_pill(id, Pill::Outline, name, cx).on_click(move |_, window, cx| does(window, cx)).into_any_element()
    };
    let add = button("add", "Add…", |window, cx| profiles::open(Form::Add, window, cx));
    entries.push(entry("Profiles", "Add a profile".into(), "For another person, or another taste.", add));
    let import = button("import", "Import…", |_, cx| profiles::import(cx));
    let import = entry("Profiles", "Import a library".into(), "Opens an exported file as a new profile.", import);
    // Of the last import
    let more = under_way(TaskKind::Details, cx);
    entries.push(Entry { more: more.into_iter().collect(), ..import });

    let Some(current) = profiles.current().cloned() else { return entries };
    let has_pin = current.has_pin;
    let is_local = current.kind == ProfileKind::Local;
    if let Some(account) = profiles.account().filter(|_| current.kind == ProfileKind::Google) {
        let (about, control) = if profiles.is_signed_out() {
            let again = button("sign-in", "Sign in again…", |window, cx| profiles::open(Form::SignInAgain, window, cx));
            ("You’re signed out. Pages you have seen can still be opened, but nothing can be changed.", again)
        } else {
            let out = button("sign-out", "Sign out", |_, cx| request(ProfileRequest::SignOut, cx));
            ("Whose library this profile shows. Signing out keeps the profile.", out)
        };
        entries.push(entry("This profile", account.into(), about, control));
    } else if let Some(account) = profiles.account() {
        let about = "Whose music and library this profile shows.";
        let login = button("login", "Change login…", |window, cx| profiles::open(Form::SignIn, window, cx));
        let account = entry("This profile", account.into(), about, login);
        entries.push(Entry { more: under_way(TaskKind::Library, cx).into_iter().collect(), ..account });
        let name = "Use 1 star for dislikes";
        let on = stores(cx).player.read(cx).preferences().dislikes_as_star;
        let switch = Switch::new(name).checked(on).accessibility_label(name);
        let switch = switch.on_change(|on, window, cx| profiles::rate_dislikes(*on, window, cx)).into_any_element();
        let about = "Disliking a song rates it 1 star on your server, and songs with 1 star count as disliked.";
        let dislikes = entry("This profile", name.into(), about, switch);
        entries.push(Entry { more: under_way(TaskKind::Dislikes, cx).into_iter().collect(), ..dislikes });
    }
    let set = text_pill("pin", Pill::Outline, if has_pin { "Change…" } else { "Set PIN…" }, cx)
        .on_click(move |_, window, cx| profiles::open(Form::SetPin(current.clone()), window, cx));
    // Without a keyring, only the PIN keeps a login safe
    let removable = has_pin && (is_local || profiles.has_keyring());
    let remove = removable.then(|| button("remove-pin", "Remove…", |window, cx| profiles::open(Form::RemovePin, window, cx)));
    let pin = div().flex().gap_2().children(remove).child(set).into_any_element();
    let about = "Encrypts this profile, and asks for the PIN after a start and after locking. It locks together with your screen.";
    entries.push(entry("This profile", "PIN".into(), about, pin));
    if is_local {
        let about = "Saves likes, playlists, subscriptions and history to a file. The file isn’t encrypted.";
        entries.push(entry("This profile", "Export library".into(), about, button("export", "Export…", |_, cx| profiles::export(cx))));
    }
    entries
}
/// How far a task is, below what started it.
fn under_way(kind: TaskKind, cx: &App) -> Option<AnyElement> {
    let task = stores(cx).tasks.read(cx).under_way(kind)?;
    let status = div().text_xs().text_color(cx.theme().muted_foreground).child(format!("{}: {}", task.title, tasks::status(task)));
    Some(div().flex().flex_col().gap_2().mt_1().child(status).child(tasks::bar(task)).into_any_element())
}

// Components

fn components(cx: &App) -> Vec<Entry> {
    let theme = cx.theme();
    let state = stores(cx).components.read(cx).state();
    let entry = |group, name: &str, about: String, control, more| Entry {
        section: Section::Components,
        group,
        picture: None,
        name: name.to_owned().into(),
        about: about.into(),
        control,
        more,
    };
    if !state.used {
        let about = "This server sends its songs itself, so nothing has to find them.".into();
        return vec![entry("Components", "No components needed", about, None, vec![])];
    }
    let automatic = toggle("Update automatically", state.automatic, |on| Command::Components(ComponentsCommand::SetAutomatic(on)));
    let checked = match state.checked {
        _ if state.checking => "Under way".into(),
        Some(checked) => ago(checked),
        None => "Never".into(),
    };
    let problem = state.problem.clone().filter(|_| !state.checking).map(|problem| failure(problem, cx).into_any_element());
    let check = text_pill("check", Pill::Outline, "Check for updates", cx).on_click(|_, _, cx| obey(ComponentsCommand::Check, cx));
    let mut entries = vec![
        entry(
            "Updates",
            "Update automatically",
            "Looks for updates once a day, and tries each on a song first.".into(),
            Some(automatic),
            vec![],
        ),
        entry("Updates", "Last check", checked, Some(disabled(check, state.checking).into_any_element()), problem.into_iter().collect()),
    ];
    let (dependencies, components): (Vec<_>, Vec<_>) = state.components.iter().partition(|component| component.is_dependency);
    for component in components.into_iter().chain(dependencies) {
        let Component { id, name, purpose, is_dependency, version, previous, size, is_given, state: now } = component;
        let status = match now {
            ComponentState::Missing => Some("Not installed".into()),
            ComponentState::Downloading(percent) => Some(format!("Downloading, {percent}%")),
            ComponentState::Preparing => Some("Preparing".into()),
            ComponentState::Ready if *is_given => Some("Updated with Avocado".into()),
            ComponentState::Ready | ComponentState::Failed(_) => None,
        };
        let facts = [version.clone(), size.map(megabytes), status].into_iter().flatten().collect::<Vec<_>>().join(" • ");
        let busy = matches!(now, ComponentState::Downloading(_) | ComponentState::Preparing);
        let mut more = vec![div().text_xs().text_color(theme.muted_foreground).child(facts).into_any_element()];
        if busy {
            let bar = Progress::new(SharedString::from(format!("{id} progress"))).accessibility_label(name.clone()).h(px(4.)).mt_1();
            let bar = if let ComponentState::Downloading(percent) = now { bar.value(f32::from(*percent)) } else { bar.loading(true) };
            more.push(bar.into_any_element());
        }
        let install = ComponentsCommand::Install(id.clone());
        let mut control = version.as_ref().filter(|_| !busy && !state.checking && !is_given).map(|_| {
            let (install, back) = (install.clone(), previous.clone().map(|version| (version, ComponentsCommand::GoBack(id.clone()))));
            let look = Round::of(36., 20.);
            round(SharedString::from(format!("{id} more")), "MORE_VERT", format!("More about {name}"), look, cx)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    let install = install.clone();
                    menu.min_w(px(242.))
                        .item(menu_item("Reinstall", Some("OFFLINE_DOWNLOAD")).on_click(move |_, _, cx| obey(install.clone(), cx)))
                        .when_some(back.clone(), |menu, (version, back)| {
                            let item = menu_item(format!("Switch to {version}"), Some("ARROW_BACK"));
                            menu.item(item.on_click(move |_, _, cx| obey(back.clone(), cx)))
                        })
                })
                .into_any_element()
        });
        if let ComponentState::Failed(reason) = now {
            more.push(failure(reason.clone(), cx).into_any_element());
            let again = text_pill(SharedString::from(format!("{id} again")), Pill::Outline, "Try again", cx);
            let again = disabled(again.on_click(move |_, _, cx| obey(install.clone(), cx)), state.checking);
            control = Some(div().flex().items_center().gap_2().child(again).children(control).into_any_element());
        }
        entries.push(entry(if *is_dependency { "Dependencies" } else { "Components" }, name, purpose.clone(), control, more));
    }
    entries
}
const UPDATES: &str = "Updates";
/// Only for an AppImage. Other builds are updated by what installed them.
fn package(cx: &App) -> Vec<Entry> {
    let state = stores(cx).package.read(cx).state();
    if !state.used {
        return vec![];
    }
    let PackageState { version, automatic, in_menu, checking, checked, downloading, ready, previous, problem, .. } = state;
    let entry = |group, name: SharedString, about: String, control, more| Entry {
        section: if group == UPDATES { Section::About } else { Section::General },
        group,
        picture: None,
        name,
        about: about.into(),
        control: Some(control),
        more,
    };
    let about = match (downloading, ready, checked) {
        (Some(percent), ..) => format!("Downloading a new version, {percent}%"),
        _ if *checking => "Looking for a new version".into(),
        (_, Some(ready), _) => format!("Version {ready} is ready. A restart takes a moment, and pauses the music."),
        (.., Some(checked)) => format!("Last check for updates: {}", ago(*checked).to_lowercase()),
        _ => "Not checked for updates yet".into(),
    };
    let control = if ready.is_some() && !checking {
        text_pill("update", Pill::Solid, "Restart to update", cx)
            .on_click(|_, _, cx| send(Command::Package(PackageCommand::Restart), cx))
            .into_any_element()
    } else {
        let check = text_pill("check app", Pill::Outline, "Check for updates", cx)
            .on_click(|_, _, cx| send(Command::Package(PackageCommand::Check), cx));
        disabled(check, *checking).into_any_element()
    };
    let bar = downloading.map(|percent| {
        let bar = Progress::new("download").accessibility_label("Download of the new version");
        bar.h(px(4.)).mt_1().value(f32::from(percent)).into_any_element()
    });
    let problem = problem.clone().filter(|_| !checking).map(|problem| failure(problem, cx).into_any_element());
    let mut entries = vec![
        entry(
            "Startup",
            "Show in the app menu".into(),
            "Adds Avocado to the apps of your desktop, with its icon.".into(),
            toggle("Show in the app menu", *in_menu, |on| Command::Package(PackageCommand::SetInMenu(on))),
            vec![],
        ),
        entry(UPDATES, format!("Avocado {version}").into(), about, control, bar.into_iter().chain(problem).collect()),
        entry(
            UPDATES,
            "Update Avocado automatically".into(),
            "Looks once a day, and downloads what is new. You get it with the next start.".into(),
            toggle("Update Avocado automatically", *automatic, |on| Command::Package(PackageCommand::SetAutomatic(on))),
            vec![],
        ),
    ];
    // After going back, both can be the same
    if let Some(previous) = previous.as_ref().filter(|_| previous != ready) {
        let back = text_pill("go back", Pill::Outline, format!("Restart with {previous}"), cx)
            .on_click(|_, _, cx| send(Command::Package(PackageCommand::GoBack), cx));
        entries.push(entry(
            UPDATES,
            "Previous version".into(),
            "If this version gives you trouble. A newer one that you leave isn’t installed again by itself.".into(),
            disabled(back, *checking).into_any_element(),
            vec![],
        ));
    }
    entries
}
fn failure(reason: String, cx: &App) -> Div {
    div().text_xs().text_color(cx.theme().danger).child(reason)
}
fn obey(command: ComponentsCommand, cx: &App) {
    send(Command::Components(command), cx);
}
fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1e6).ceil())
}
fn ago(seconds: u64) -> String {
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let minutes = then.elapsed().unwrap_or_default().as_secs() / 60;
    let (count, unit) = match minutes {
        0 => return "Just now".into(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

// About

/// What is worth knowing when something goes wrong. Nothing about the listener.
fn details(cx: &App) -> Vec<(SharedString, SharedString)> {
    let system = format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH);
    let mut details = vec![("Avocado".into(), VERSION.into()), ("System".into(), system.into())];
    for component in &stores(cx).components.read(cx).state().components {
        let version = component.version.clone().unwrap_or_else(|| "Not installed".into());
        details.push((component.name.clone().into(), version.into()));
    }
    details
}
/// `updates`: what can be set there.
fn about(updates: Vec<AnyElement>, cx: &App) -> Vec<AnyElement> {
    let theme = cx.theme();
    let details = details(cx);
    let copied = details.iter().map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>().join("\n");
    let rows = details.into_iter().map(|(name, value)| {
        let value = div().min_w_0().truncate().text_color(theme.muted_foreground).child(value);
        div().flex().items_center().justify_between().gap_4().px_4().py_3().text_sm().child(name).child(value)
    });
    let copy = text_pill("copy", Pill::Outline, "Copy details", cx).on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        toast("Details copied", cx);
    });
    let folder = text_pill("folder", Pill::Outline, "Open settings folder", cx).on_click(|_, _, cx| match Paths::find() {
        Ok(paths) => cx.open_with_system(&paths.config),
        Err(error) => toast(error.to_string(), cx),
    });
    let shortcuts = text_pill("shortcuts", Pill::Outline, "Keyboard shortcuts…", cx)
        .on_click(|_, window, cx| dialogs::open(Dialog::Shortcuts, window, cx));
    let logo = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_4()
        .child(img("avocado/icon.svg").size_12())
        .child(div().flex().flex_col().gap_1().child(div().display(20.).child("Avocado")).child(
            div().text_sm().text_color(theme.muted_foreground).child("A desktop player for YouTube Music and your own music server"),
        ))
        .into_any_element();
    let details = group("Details".into(), rows.collect(), cx);
    let actions = div().flex().flex_none().flex_wrap().gap_2().child(copy).child(folder).child(shortcuts).into_any_element();
    [logo].into_iter().chain(updates).chain([details, actions]).collect()
}
