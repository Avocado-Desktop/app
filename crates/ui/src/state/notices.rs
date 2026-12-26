use std::time::Duration;

use gpui_kit::{Context, SharedString, Task};

const SHOWN_FOR: Duration = Duration::from_secs(4);

/// One short message at a time. A new one takes the place of the last.
#[derive(Default)]
pub struct Notices {
    current: Option<SharedString>,
    hide: Option<Task<()>>,
}
impl Notices {
    pub fn current(&self) -> Option<&SharedString> {
        self.current.as_ref()
    }
    pub fn show(&mut self, text: SharedString, cx: &mut Context<Self>) {
        self.current = Some(text);
        self.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWN_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.current = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
}
