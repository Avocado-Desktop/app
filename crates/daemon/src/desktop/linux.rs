use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::Duration,
};

use anyhow::{Context, Result};
use ksni::{Icon, MenuItem, ToolTip, Tray, TrayMethods, menu::StandardItem};
use resvg::{tiny_skia::Pixmap, usvg};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};

use crate::{
    player::{Handle, Now},
    protocol::Command,
    queue::Song,
};

const ICON: &str = include_str!("../../../../assets/icon.svg");
const ICON_SIZES: [u32; 3] = [22, 44, 64];
const COVER_SIZE: u32 = 512;

pub struct Desktop {
    has_tray: Arc<AtomicBool>,
}
impl Desktop {
    /// Keeps both up to date for as long as the player runs.
    pub async fn start(player: Handle, covers: PathBuf) -> Self {
        let has_tray = Arc::new(AtomicBool::new(false));
        let icons = ICON_SIZES.iter().filter_map(|size| icon(*size).inspect_err(|error| tracing::warn!("Tray icon: {error}")).ok());
        let tray = AppTray { player: player.clone(), available: has_tray.clone(), icons: icons.collect(), title: None, playing: false };
        let tray = tray.spawn().await.inspect_err(|error| tracing::warn!("There will be no tray icon: {error}")).ok();
        has_tray.store(tray.is_some(), SeqCst);
        let mut controls = media_controls(&player).inspect_err(|error| tracing::warn!("Media keys won't work: {error}")).ok();

        let mut now = player.now();
        tokio::spawn(async move {
            let mut shown = None;
            loop {
                let Now { status, song, .. } = now.borrow_and_update().clone();
                let title = song.as_ref().map(|song| format!("{} • {}", song.text("title"), song.text("shortBylineText")));
                if let Some(tray) = &tray {
                    let playing = status.playing;
                    tray.update(|tray| (tray.title, tray.playing) = (title, playing)).await;
                }
                if let Some(controls) = &mut controls {
                    let id = song.as_ref().map(|song| (song.id, status.duration.to_bits()));
                    if shown != id {
                        shown = id;
                        describe(controls, song.as_ref(), status.duration, &covers);
                    }
                    let progress = Some(MediaPosition(Duration::try_from_secs_f64(status.position).unwrap_or_default()));
                    let playback = match (&song, status.playing) {
                        (None, _) => MediaPlayback::Stopped,
                        (_, true) => MediaPlayback::Playing { progress },
                        (_, false) => MediaPlayback::Paused { progress },
                    };
                    // Fails only when D-Bus went away
                    let _ = controls.set_playback(playback);
                    let _ = controls.set_volume(if status.muted { 0. } else { f64::from(status.volume) / 100. });
                }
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

fn media_controls(player: &Handle) -> Result<MediaControls> {
    let config = PlatformConfig { display_name: "Avocado", dbus_name: "avocado", hwnd: None };
    let failed = |error| anyhow::anyhow!("{error:?}");
    let mut controls = MediaControls::new(config).map_err(failed)?;
    let player = player.clone();
    let on_event = move |event| {
        let command = match event {
            MediaControlEvent::Play => Command::Play,
            MediaControlEvent::Pause | MediaControlEvent::Stop => Command::Pause,
            MediaControlEvent::Toggle => Command::Toggle,
            MediaControlEvent::Next => Command::Next,
            MediaControlEvent::Previous => Command::Previous,
            MediaControlEvent::SeekBy(SeekDirection::Forward, by) => Command::SeekBy(by.as_secs_f64()),
            MediaControlEvent::SeekBy(SeekDirection::Backward, by) => Command::SeekBy(-by.as_secs_f64()),
            MediaControlEvent::SetPosition(MediaPosition(to)) => Command::Seek(to.as_secs_f64()),
            MediaControlEvent::SetVolume(volume) => Command::SetVolume { volume: volume as f32 * 100., muted: false },
            MediaControlEvent::Raise => Command::Show { token: None },
            MediaControlEvent::Quit => Command::Quit,
            _ => return,
        };
        player.send(command);
    };
    controls.attach(on_event).map_err(failed)?;
    Ok(controls)
}
fn describe(controls: &mut MediaControls, song: Option<&Song>, duration: f64, covers: &Path) {
    let Some(song) = song else {
        let _ = controls.set_metadata(MediaMetadata::default());
        return;
    };
    let cover = song.cover().and_then(|url| match url.strip_prefix("/img/").and_then(|file| file.strip_suffix(".svg")) {
        Some(id) => cover_file(id, covers).inspect_err(|error| tracing::warn!("Cover for the desktop: {error}")).ok(),
        None => Some(url.to_owned()),
    });
    let _ = controls.set_metadata(MediaMetadata {
        title: Some(&song.text("title")),
        artist: Some(&song.text("shortBylineText")),
        album: None,
        cover_url: cover.as_deref(),
        duration: Duration::try_from_secs_f64(duration).ok(),
    });
}
/// Covers of the catalog are drawn by this process and need the token; the desktop gets a file instead.
fn cover_file(id: &str, folder: &Path) -> Result<String> {
    let name: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    let path = folder.join(format!("{name}.png"));
    if !path.exists() {
        let png = render(&avocado_catalog::cover_svg(id), COVER_SIZE)?.encode_png()?;
        crate::instance::write_atomically(&path, &png)?;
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
