use avocado_daemon::protocol::PackageState;
use gpui_kit::Context;

use super::toast;

/// What the background process tells about new versions of Avocado.
#[derive(Default)]
pub struct Package(PackageState);
impl Package {
    pub fn state(&self) -> &PackageState {
        &self.0
    }
    pub fn receive(&mut self, state: &PackageState, cx: &mut Context<Self>) {
        if *state == self.0 {
            return;
        }
        if let Some(version) = state.ready.as_ref().filter(|_| state.ready != self.0.ready) {
            toast(format!("Avocado {version} is ready. Restart it in Settings → About, or get it the next time you start."), cx);
        }
        self.0 = state.clone();
        cx.notify();
    }
}
