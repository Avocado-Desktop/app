//! The moving picture of the current song, over its cover.
use std::{mem, sync::Arc, time::Duration};

use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, RenderImage, Role, StatefulInteractiveElement, Styled, StyledImage,
    Task, Window, base::TestSupportExt, div, img,
};

use crate::{
    state::stores,
    theme::u,
    video::{End, Film, Frame, Reel},
};

/// How often to look for a frame that isn't ready.
const SOON: Duration = Duration::from_millis(15);
/// The position is corrected now and then without a word.
const LOOK_AGAIN: f64 = 0.25;
/// Seconds. Going back this far is no correction any more, and going forward this far isn't being late.
const BACK: f64 = 0.3;
const FORWARD: f64 = 5.;

pub struct Video {
    film: Film,
    reel: Reel,
    shown: Option<Frame>,
    /// `shown` is from before the last jump.
    outdated: bool,
    /// To be removed from the graphics card.
    old: Vec<Arc<RenderImage>>,
    position: f64,
    failed: bool,
    waiting: Option<Task<()>>,
}
impl Video {
    pub fn new(video_id: &str, cx: &mut Context<Self>) -> Self {
        let player = stores(cx).player.clone();
        cx.observe(&player, |this, _, cx| this.follow(cx)).detach();
        cx.on_release(|this, cx| {
            let shown = this.shown.take().map(|frame| frame.image);
            this.old.drain(..).chain(shown).for_each(|image| cx.drop_image(image, None));
        })
        .detach();
        let film = Film::new(stores(cx).api.clone(), video_id);
        let position = player.read(cx).position();
        let reel = Reel::start(&film, position);
        let mut this = Self { film, reel, shown: None, outdated: true, old: vec![], position, failed: false, waiting: None };
        this.follow(cx);
        this
    }
    /// There is a frame to look at.
    pub fn is_shown(&self) -> bool {
        self.shown.is_some()
    }
    pub fn has_failed(&self) -> bool {
        self.failed
    }
    /// Shows what belongs to the sound, and comes back when that changes.
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.waiting = None;
        if self.failed {
            return;
        }
        let player = stores(cx).player.read(cx);
        let (position, speed, moving) = (player.position(), player.status().speed, player.is_playing() && !player.is_waiting());
        if position < self.position - BACK || position > self.position + FORWARD {
            self.reel = Reel::start(&self.film, position);
            self.outdated = true;
        }
        self.position = position;
        if let Some(frame) = self.reel.frame_at(position) {
            self.old.extend(self.shown.replace(frame).map(|frame| frame.image));
            self.outdated = false;
            cx.notify();
        }
        let wait = match (self.reel.next_at(), self.reel.end()) {
            _ if !moving && !self.outdated => return,
            (Some(next), _) if moving => Duration::from_secs_f64(((next - position) / speed.max(0.01)).clamp(0.001, LOOK_AGAIN)),
            // The first frame comes a little later than the sound
            (Some(_), _) | (None, None) => SOON,
            (None, Some(End::Reached)) => return,
            (None, Some(End::Failed)) => {
                self.failed = true;
                self.old.extend(self.shown.take().map(|frame| frame.image));
                return cx.notify();
            }
        };
        self.waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| this.follow(cx));
        }));
    }
}
impl Render for Video {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        for image in mem::take(&mut self.old) {
            let _ = window.drop_image(image);
        }
        let frame =
            self.shown.as_ref().map(|frame| img(frame.image.clone()).size_full().object_fit(gpui_kit::ObjectFit::Cover).rounded(u(8.)));
        let picture = |frame| div().id("moving").test_support().role(Role::Image).aria_label("Moving picture").size_full().child(frame);
        div().size_full().children(frame.map(picture))
    }
}
