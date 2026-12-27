//! The tray icon, and the desktop's media controls and keys. Only on Linux so far.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod mpris;
#[cfg(target_os = "linux")]
mod notify;
#[cfg(target_os = "linux")]
mod screen;
#[cfg(target_os = "linux")]
pub use linux::Desktop;

#[cfg(not(target_os = "linux"))]
pub struct Desktop;
#[cfg(not(target_os = "linux"))]
impl Desktop {
    pub async fn start(
        _: crate::player::Handle,
        _: std::sync::Arc<crate::backend::Backend>,
        _: std::sync::Arc<crate::profiles::Profiles>,
        _: std::path::PathBuf,
    ) -> Self {
        Self
    }
    pub fn has_tray(&self) -> bool {
        false
    }
}
