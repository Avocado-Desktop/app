use avocado_daemon::protocol::ComponentsState;
use gpui_kit::Context;

use super::toast;

/// The programs that find songs, as the background process tells about them.
#[derive(Default)]
pub struct Components(ComponentsState);
impl Components {
    pub fn state(&self) -> &ComponentsState {
        &self.0
    }
    pub fn receive(&mut self, state: &ComponentsState, cx: &mut Context<Self>) {
        if state.getting_ready && !self.0.getting_ready {
            toast("Getting ready to play songs. This happens once.", cx);
        }
        if *state != self.0 {
            self.0 = state.clone();
            cx.notify();
        }
    }
}
