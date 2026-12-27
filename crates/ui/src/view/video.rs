//! The moving picture of the current song, over its cover.
use std::{mem, sync::Arc};

use avocado_mpv::Pace;
use gpui_kit::{
    App, Context, InteractiveElement, IntoElement, ObjectFit, ParentElement, Render, RenderImage, Role, StatefulInteractiveElement, Styled,
    StyledImage, Task, Window, base::TestSupportExt, div, img,
};

use crate::{state::stores, theme::u, video::Reel};

pub struct Video {
    reel: Option<Reel>,
    shown: Option<Arc<RenderImage>>,
    /// To be removed from the graphics card.
    old: Vec<Arc<RenderImage>>,
    problem: Option<&'static str>,
    _frames: Task<()>,
}
fn pace(cx: &App) -> Pace {
    let player = stores(cx).player.read(cx);
    Pace { position: player.position(), speed: player.status().speed, moving: player.is_playing() && !player.is_waiting() }
}
impl Video {
    pub fn new(video_id: &str, size: (u32, u32), cx: &mut Context<Self>) -> Self {
        cx.observe(&stores(cx).player.clone(), |this, _, cx| {
            if let Some(reel) = &this.reel {
                reel.follow(pace(cx));
            }
        })
        .detach();
        cx.on_release(|this, cx| this.old.drain(..).chain(this.shown.take()).for_each(|image| cx.drop_image(image, None))).detach();
        let reel = Reel::start(stores(cx).api.clone(), video_id, size, pace(cx));
        let reel = reel.inspect_err(|error| tracing::warn!("A video can't be shown: {error}")).ok();
        let problem = reel.is_none().then_some("The video couldn’t be loaded.");
        let screen = reel.as_ref().map(|reel| reel.screen().clone());
        let frames = cx.spawn(async move |this, cx| {
            let Some(screen) = screen else { return };
            loop {
                screen.changed.notified().await;
                if this.update(cx, |this, cx| this.look(cx)).is_err() {
                    return;
                }
            }
        });
        Self { reel, shown: None, old: vec![], problem, _frames: frames }
    }
    /// There is a frame to look at.
    pub fn is_shown(&self) -> bool {
        self.shown.is_some()
    }
    /// Why there is none.
    pub fn problem(&self) -> Option<&'static str> {
        self.problem
    }
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(reel) = &self.reel else { return };
        self.problem = reel.problem();
        if self.problem.is_some() {
            self.reel = None;
            self.old.extend(self.shown.take());
        } else if let Some(frame) = reel.frame() {
            self.old.extend(self.shown.replace(frame));
        }
        cx.notify();
    }
}
impl Render for Video {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        for image in mem::take(&mut self.old) {
            let _ = window.drop_image(image);
        }
        let frame = self.shown.as_ref().map(|frame| img(frame.clone()).size_full().object_fit(ObjectFit::Cover).rounded(u(8.)));
        let picture = |frame| div().id("moving").test_support().role(Role::Image).aria_label("Moving picture").size_full().child(frame);
        div().size_full().children(frame.map(picture))
    }
}
