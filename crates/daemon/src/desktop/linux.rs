use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
};

use anyhow::{Context, Result};
use ksni::{Icon, MenuItem, ToolTip, Tray, TrayMethods, menu::StandardItem};
use resvg::{tiny_skia::Pixmap, usvg};

use super::{mpris, notify, screen};
use crate::{
    backend::Backend,
    instance,
    player::{Handle, Now},
    profiles::Profiles,
    protocol::Command,
};

const ICON: &str = include_str!("../../../../assets/icon.svg");
const ICON_SIZES: [u32; 3] = [22, 44, 64];
pub const COVER_SIZE: u32 = 512;

pub struct Desktop {
    has_tray: Arc<AtomicBool>,
}
impl Desktop {
    /// Shows what plays for as long as the player runs.
    pub async fn start(player: Handle, backend: Arc<Backend>, profiles: Arc<Profiles>, covers: PathBuf) -> Self {
        let has_tray = Arc::new(AtomicBool::new(false));
        let icons = ICON_SIZES.iter().filter_map(|size| icon(*size).inspect_err(|error| tracing::warn!("Tray icon: {error}")).ok());
        let tray = AppTray { player: player.clone(), available: has_tray.clone(), icons: icons.collect(), title: None, playing: false };
        // A sandbox doesn't let it have the name that belongs to its process, and no desktop needs it
        let tray = tray.disable_dbus_name(instance::flatpak().is_some());
        let tray = tray.spawn().await.inspect_err(|error| tracing::warn!("There will be no tray icon: {error}")).ok();
        has_tray.store(tray.is_some(), SeqCst);
        match mpris::start(zbus::connection::Builder::session(), player.clone(), backend.clone(), covers.clone()).await {
            Ok(bus) => {
                screen::follow(bus.clone(), profiles);
                tokio::spawn(notify::run(bus, player.now(), backend, covers));
            }
            Err(error) => tracing::warn!("Media keys, controls and notifications won't work: {error}"),
        }

        let Some(tray) = tray else { return Self { has_tray } };
        let mut now = player.now();
        tokio::spawn(async move {
            loop {
                let Now { status, song, .. } = now.borrow_and_update().clone();
                let title = song.as_ref().map(|song| format!("{} • {}", song.text("title"), song.text("shortBylineText")));
                let playing = status.playing;
                tray.update(|tray| (tray.title, tray.playing) = (title, playing)).await;
                if now.changed().await.is_err() {
                    return;
                }
            }
        });
        Self { has_tray }
    }
    pub fn has_tray(&self) -> bool {
        self.has_tray.load(SeqCst)
    }
}

/// Some covers are drawn by this process and need the token; the desktop gets a file instead.
pub fn cover_file(id: &str, folder: &Path) -> Result<String> {
    let name: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    let path = folder.join(format!("{name}.png"));
    if !path.exists() {
        let png = render(&avocado_library::cover_svg(id), COVER_SIZE)?.encode_png()?;
        instance::write_atomically(&path, &png)?;
    }
    let url = url::Url::from_file_path(fs::canonicalize(&path)?).map_err(|()| io::Error::other("not an absolute path"))?;
    Ok(url.into())
}

fn render(svg: &str, size: u32) -> Result<Pixmap> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default())?;
    let mut pixmap = Pixmap::new(size, size).context("no size")?;
    let scale = size as f32 / tree.size().width();
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Ok(pixmap)
}
fn icon(size: u32) -> Result<Icon> {
    let argb = |pixel: &resvg::tiny_skia::PremultipliedColorU8| {
        let color = pixel.demultiply();
        [color.alpha(), color.red(), color.green(), color.blue()]
    };
    let data = render(ICON, size)?.pixels().iter().flat_map(argb).collect();
    Ok(Icon { width: size as i32, height: size as i32, data })
}

struct AppTray {
    player: Handle,
    available: Arc<AtomicBool>,
    icons: Vec<Icon>,
    title: Option<String>,
    playing: bool,
}
impl AppTray {
    fn item(&self, label: &str, enabled: bool, command: Command) -> MenuItem<Self> {
        let activate = Box::new(move |tray: &mut Self, token| {
            tray.player.send(if let Command::Show { .. } = command { Command::Show { token } } else { command.clone() });
        });
        StandardItem { label: label.into(), enabled, activate, ..Default::default() }.into()
    }
}
impl Tray for AppTray {
    fn id(&self) -> String {
        "avocado".into()
    }
    fn title(&self) -> String {
        "Avocado".into()
    }
    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icons.clone()
    }
    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: "Avocado".into(), description: self.title.clone().unwrap_or_default(), ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32, token: Option<String>) {
        self.player.send(Command::Show { token });
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let has_song = self.title.is_some();
        vec![
            self.item("Open Avocado", true, Command::Show { token: None }),
            MenuItem::Separator,
            self.item(if self.playing { "Pause" } else { "Play" }, has_song, Command::Toggle),
            self.item("Next", has_song, Command::Next),
            self.item("Previous", has_song, Command::Previous),
            MenuItem::Separator,
            self.item("Quit", true, Command::Quit),
        ]
    }
    fn tray_available(&self) {
        self.available.store(true, SeqCst);
    }
    fn tray_unavailable(&self, _: ksni::Error) -> bool {
        self.available.store(false, SeqCst);
        // It may come back, for example when the panel restarts
        true
    }
}
