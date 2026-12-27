//! A page: whatever tree a response holds, flattened into lines so that only the visible ones are drawn.
use std::{ops::Range, rc::Rc, sync::Arc, time::Duration};

use anyhow::Result;
use avocado_daemon::protocol::Part;
use avocado_innertube::{
    ChipCloudChipRenderer, Endpoint, ListPart, MusicCarouselShelfBasicHeaderRenderer, MusicImmersiveHeaderRenderer,
    MusicNavigationButtonRenderer, MusicResponsiveListItemRenderer, MusicTwoRowItemRenderer, Only, PageResponse, Renderer, Text,
};
use gpui_kit::{
    AnyElement, App, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ListAlignment, ListOffset, ListState, ObjectFit,
    ParentElement, Render, RenderImage, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, StyledImage, Task, Window,
    base::TestSupportExt,
    component::{ActiveTheme, scroll::ScrollableElement},
    div, img, linear_color_stop, linear_gradient, list, point,
    prelude::FluentBuilder,
    px, retain_all,
};
use serde_json::{Value, json};

use super::{
    items::{RowLook, card, navigation_button, row},
    nodes::{Env, button, more_pill, node},
    parts::{Pill, Round, disabled, nothing_here, round, spinner, text_pill, thumbnail},
    text::rich,
};
use crate::{
    actions::dispatch,
    blur::blurred,
    state::{PagePosition, Place, Visit, stores},
    theme::{Metrics, TOP_BAR, Typography, u},
};

/// How far beyond the window's edges lines are prepared. The next part of a list is asked for when its end gets this close.
const AHEAD: f32 = 600.;
const BACKDROP: f32 = 640.;
/// The left one of two columns.
const SIDE: f32 = 261.;
const SIDE_GAP: f32 = 40.;
/// When it is above the right one instead.
const SIDE_ALONE: f32 = 420.;

enum Item {
    Card(Rc<MusicTwoRowItemRenderer>),
    Row(Rc<MusicResponsiveListItemRenderer>),
    Button(Rc<MusicNavigationButtonRenderer>),
    Other(Rc<Renderer>),
}
impl From<Renderer> for Item {
    fn from(data: Renderer) -> Self {
        match data {
            Renderer::MusicTwoRowItemRenderer(card) => Self::Card(Rc::from(card)),
            Renderer::MusicResponsiveListItemRenderer(row) => Self::Row(Rc::from(row)),
            Renderer::MusicNavigationButtonRenderer(button) => Self::Button(Rc::from(button)),
            other => Self::Other(Rc::new(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum GridKind {
    Covers,
    Small,
    Buttons,
}
struct Carousel {
    header: Option<Rc<MusicCarouselShelfBasicHeaderRenderer>>,
    items: Vec<Item>,
    per_column: usize,
    scroll: ScrollHandle,
}

/// What a list's next part is made of.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Continues {
    Sections,
    Rows { stacked: bool },
    Grid(GridKind),
}
struct More {
    token: String,
    continues: Continues,
    search: bool,
    state: Loading,
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Loading {
    Idle,
    Busy,
    Failed,
}

enum Body {
    Node(Rc<Renderer>),
    Heading(Text),
    Row { data: Rc<MusicResponsiveListItemRenderer>, stacked: bool },
    Carousel(Rc<Carousel>),
    Grid { kind: GridKind, items: Rc<Vec<Item>> },
    Button(Text, Endpoint),
    More(More),
}
struct Block {
    /// Lasts as long as the page, wherever the block moves to.
    id: usize,
    /// Free space above.
    gap: f32,
    body: Body,
}

/// What the list draws: a block, or one row of a grid.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    block: usize,
    cells: Option<Range<usize>>,
}

impl Line {
    /// Its block and first cell.
    fn start(&self) -> (usize, usize) {
        (self.block, self.cells.as_ref().map_or(0, |cells| cells.start))
    }
}

/// Turns the tree into blocks.
struct Flattener<'a> {
    next_id: &'a mut usize,
    blocks: Vec<Block>,
    gap: f32,
    section_gap: f32,
    search: bool,
}
impl Flattener<'_> {
    fn push(&mut self, body: Body) {
        *self.next_id += 1;
        self.blocks.push(Block { id: *self.next_id, gap: std::mem::take(&mut self.gap), body });
    }
    fn more(&mut self, token: Option<String>, continues: Continues) {
        if let Some(token) = token {
            self.push(Body::More(More { token, continues, search: self.search, state: Loading::Idle }));
        }
    }
    fn part(&mut self, ListPart { items, token }: ListPart, continues: Continues) {
        match continues {
            Continues::Sections => self.sections(items),
            Continues::Rows { stacked } => items.into_iter().for_each(|item| self.row(item, stacked)),
            Continues::Grid(kind) => {
                if !items.is_empty() {
                    self.push(Body::Grid { kind, items: Rc::new(items.into_iter().map(Item::from).collect()) });
                }
            }
        }
        self.more(token, continues);
    }
    fn sections(&mut self, sections: Vec<Renderer>) {
        // Search results come in small groups that read as one list
        let grouped = sections.iter().any(|section| matches!(section, Renderer::ItemSectionRenderer(_)));
        for section in sections {
            if !self.blocks.is_empty() && !grouped {
                self.gap = self.gap.max(self.section_gap);
            }
            self.section(section);
        }
    }
    fn row(&mut self, data: Renderer, stacked: bool) {
        match data {
            Renderer::MusicResponsiveListItemRenderer(data) => self.push(Body::Row { data: Rc::from(data), stacked }),
            other => self.section(other),
        }
    }
    fn section(&mut self, data: Renderer) {
        match data {
            Renderer::MusicShelfDividerRenderer(_) => {}
            Renderer::SingleColumnBrowseResultsRenderer(root) => {
                if let Some(content) = root.tabs.into_iter().next().and_then(|tab| tab.0.content) {
                    self.section(content);
                }
            }
            Renderer::TabbedSearchResultsRenderer(root) => {
                let at = root.tabs.iter().position(|tab| tab.selected).unwrap_or(0);
                if let Some(content) = root.tabs.into_iter().nth(at).and_then(|tab| tab.0.content) {
                    self.section(content);
                }
            }
            Renderer::SectionListRenderer(data) => {
                if let Some(header) = data.header {
                    let library = matches!(header, Renderer::MusicSideAlignedItemRenderer(_));
                    if library {
                        // Its filters sit closer to the top than other pages' chips
                        self.gap = -20.;
                    }
                    self.push(Body::Node(Rc::new(header)));
                    self.gap = if library { 36. } else { 40. };
                    let part = ListPart::new(data.contents, &data.continuations);
                    // The gap above the first section is already set
                    let (gap, sections) = (self.gap, self.blocks.len());
                    self.part(part, Continues::Sections);
                    if let Some(first) = self.blocks.get_mut(sections) {
                        first.gap = gap;
                    }
                } else {
                    self.part(ListPart::new(data.contents, &data.continuations), Continues::Sections);
                }
            }
            Renderer::ItemSectionRenderer(data) => data.contents.into_iter().for_each(|item| self.row(item, false)),
            Renderer::MusicShelfRenderer(data) => {
                if let Some(title) = data.title {
                    self.push(Body::Heading(title));
                    self.gap = 16.;
                }
                for part in data.subheaders {
                    self.push(Body::Node(Rc::new(part)));
                    self.gap = 16.;
                }
                self.part(ListPart::new(data.contents, &data.continuations), Continues::Rows { stacked: false });
                if let (Some(text), Some(endpoint)) = (data.bottom_text, data.bottom_endpoint) {
                    self.gap = 16.;
                    self.push(Body::Button(text, endpoint));
                }
            }
            Renderer::MusicPlaylistShelfRenderer(data) => {
                if let Some(header) = data.header {
                    self.push(Body::Node(Rc::new(header)));
                    self.gap = 16.;
                }
                // The response doesn't ask for it, but playlist rows are always two lines
                self.part(ListPart::new(data.contents, &data.continuations), Continues::Rows { stacked: true });
            }
            Renderer::GridRenderer(data) => {
                if let Some(header) = data.header {
                    self.push(Body::Node(Rc::new(header)));
                    self.gap = 24.;
                }
                let kind = match data.items.first() {
                    Some(Renderer::MusicNavigationButtonRenderer(_)) => GridKind::Buttons,
                    _ if data.item_size.as_deref().is_some_and(|size| size.ends_with("SMALL")) => GridKind::Small,
                    _ => GridKind::Covers,
                };
                self.part(ListPart::new(data.items, &data.continuations), Continues::Grid(kind));
            }
            Renderer::MusicCarouselShelfRenderer(data) => {
                let per_column = data.num_items_per_column.and_then(|n| n.parse().ok()).unwrap_or(1).clamp(1, data.contents.len().max(1));
                self.push(Body::Carousel(Rc::new(Carousel {
                    header: data.header.map(|header| Rc::new(header.0)),
                    items: data.contents.into_iter().map(Item::from).collect(),
                    per_column,
                    scroll: ScrollHandle::new(),
                })));
            }
            other => self.push(Body::Node(Rc::new(other))),
        }
    }
}

/// Whole pixels for every column, and gaps that take up the rest.
fn spread(width: f32, count: usize, gap: f32) -> (f32, f32) {
    let gaps = count.saturating_sub(1) as f32;
    let column = ((width - gaps * gap) / count as f32).floor();
    (column, if count > 1 { (width - column * count as f32) / gaps } else { gap })
}
/// Columns that fit, and the width of each.
fn columns(kind: GridKind, width: f32, metrics: &Metrics) -> (usize, f32, f32) {
    let fitting = |least: f32, gap: f32| (((width + gap) / (least + gap)).floor() as usize).max(1);
    let (count, gap) = match kind {
        GridKind::Covers => (fitting(146., 24.), 24.),
        GridKind::Buttons => (fitting(240., 16.), 16.),
        GridKind::Small => (metrics.small_columns, metrics.small_gap),
    };
    let (column, gap) = spread(width, count, gap);
    (count, column, gap)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Setting {
    /// Fills the window, beneath the bars.
    Window { search: bool, visit: Visit },
    /// Inside the player page.
    Panel,
}

/// Where the lines go.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    metrics: Metrics,
    left: f32,
    width: f32,
    top: f32,
    bottom: f32,
}

pub struct Page {
    setting: Setting,
    title: Option<SharedString>,
    blocks: Vec<Block>,
    /// The header of a page in two columns.
    side: Vec<Block>,
    lines: Vec<Line>,
    /// What `lines` was made for.
    frame: Option<Frame>,
    list: ListState,
    next_id: usize,
    /// Tells a late answer for replaced data from a current one.
    revision: usize,
    /// Where to scroll to as soon as there are lines.
    awaited: Option<PagePosition>,
    /// Went there without passing what is above, so how much that is isn't known.
    skipped: bool,
    backdrop: Option<Arc<RenderImage>>,
    backdrop_url: Option<String>,
    _tasks: Vec<Task<()>>,
}

impl Page {
    pub fn new(setting: Setting, response: PageResponse, cx: &mut Context<Self>) -> Self {
        let (player, library) = (stores(cx).player.clone(), stores(cx).library.clone());
        cx.observe(&player, |_, _, cx| cx.notify()).detach();
        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        let mut this = Self {
            setting,
            title: None,
            blocks: vec![],
            side: vec![],
            lines: vec![],
            frame: None,
            list: ListState::new(0, ListAlignment::Top, px(AHEAD)),
            next_id: 0,
            revision: 0,
            awaited: None,
            skipped: false,
            backdrop: None,
            backdrop_url: None,
            _tasks: vec![],
        };
        this.replace(response, cx);
        this
    }
    /// Of a tab whose content came along with the song.
    pub fn of_node(setting: Setting, node: Renderer, cx: &mut Context<Self>) -> Self {
        Self::new(setting, PageResponse { contents: Some(node), ..Default::default() }, cx)
    }

    /// Brings back what had been loaded at the end of its lists, and where it was scrolled to.
    pub fn resume(&mut self, parts: impl IntoIterator<Item = Part<PageResponse>>, position: PagePosition, cx: &mut Context<Self>) {
        for Part { continuation, answer } in parts {
            let more =
                self.blocks.iter().find(|block| matches!(&block.body, Body::More(more) if Some(&more.token) == continuation.as_ref()));
            // An answer that came too late may be among them
            if let Some(id) = more.map(|block| block.id) {
                self.append(id, Ok(answer), cx);
            }
        }
        for (id, x) in &position.shelves {
            if let Some(Block { body: Body::Carousel(shelf), .. }) = self.block(*id) {
                shelf.scroll.set_offset(point(px(*x), px(0.)));
            }
        }
        self.awaited = Some(position);
    }
    pub fn position(&self, visit: Visit) -> PagePosition {
        if let Some(position) = &self.awaited {
            return position.clone();
        }
        let top = self.list.logical_scroll_top();
        let shelves = self.blocks.iter().filter_map(|block| match &block.body {
            Body::Carousel(shelf) => Some((block.id, shelf.scroll.offset().x.as_f32())),
            _ => None,
        });
        PagePosition {
            visit,
            line: self.lines.get(top.item_ix).map(Line::start),
            offset: top.offset_in_item.as_f32(),
            shelves: shelves.filter(|(_, x)| *x != 0.).collect(),
        }
    }
    fn scroll_to(&mut self, position: &PagePosition) {
        let line = position.line.and_then(|(block, cell)| {
            let mut lines = self.lines.iter().enumerate().rev();
            lines.find(|(_, line)| line.block == block && line.start().1 <= cell).map(|(index, _)| index)
        });
        if let Some(item_ix) = line {
            self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(position.offset) });
            self.skipped = item_ix > 0;
        }
    }

    pub fn title(&self) -> Option<&SharedString> {
        self.title.as_ref()
    }
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty() && self.side.is_empty()
    }
    /// Far enough down that the top bar needs a background.
    pub fn is_scrolled(&self) -> bool {
        self.scrolled() > 8.
    }
    fn scrolled(&self) -> f32 {
        let top = self.list.logical_scroll_top();
        // The exact distance isn't known, or needed, below the first few lines
        if top.item_ix > 12 || self.skipped { f32::MAX } else { -self.list.scroll_px_offset_for_scrollbar().y.as_f32() }
    }

    /// Shows newer data for the same place without losing the place in it.
    pub fn replace(&mut self, response: PageResponse, cx: &mut Context<Self>) {
        self.replace_beside(vec![], response, cx);
    }
    /// `side`: what stays of a page in two columns, unless the response has its own.
    fn replace_beside(&mut self, mut side: Vec<Block>, response: PageResponse, cx: &mut Context<Self>) {
        self.revision += 1;
        self.title = title_of(&response).map(Into::into);
        let backdrop = response.background.as_ref().and_then(|art| art.thumbnail.at_least(400.)).map(str::to_owned);
        let search = matches!(self.setting, Setting::Window { search: true, .. });
        let section_gap = if self.setting == Setting::Panel { 40. } else { 56. };
        // Counting from the start again gives what is still there the same ids, and with them its state
        self.next_id = side.iter().map(|block| block.id).max().unwrap_or(0);
        let mut flattener = Flattener { next_id: &mut self.next_id, blocks: vec![], gap: 0., section_gap, search };
        if let Some(header) = response.header {
            let header = with_banner(header);
            let artist = matches!(header, Renderer::MusicImmersiveHeaderRenderer(_));
            flattener.section(header);
            flattener.gap = if artist { 56. } else { 40. };
        }
        match response.contents {
            Some(Renderer::TwoColumnBrowseResultsRenderer(root)) => {
                if let Some(content) = root.tabs.into_iter().next().and_then(|tab| tab.0.content) {
                    flattener.section(content);
                }
                side = std::mem::take(&mut flattener.blocks);
                flattener.gap = 0.;
                if let Some(content) = root.secondary_contents {
                    flattener.section(content);
                }
            }
            Some(contents) => {
                let (gap, header) = (flattener.gap, flattener.blocks.len());
                flattener.section(contents);
                if let Some(first) = flattener.blocks.get_mut(header).filter(|_| header > 0) {
                    first.gap = gap;
                }
            }
            None => {}
        }
        self.blocks = flattener.blocks;
        self.side = side;
        self.frame = None;
        self.set_backdrop(backdrop, cx);
        cx.notify();
    }
    fn nodes(&self) -> impl Iterator<Item = &Renderer> {
        self.blocks.iter().filter_map(|block| match &block.body {
            Body::Node(node) => Some(&**node),
            _ => None,
        })
    }
    /// Shows another list beneath the same filters, which `token` was asked for with.
    pub fn reload(&mut self, mut response: PageResponse, token: &str, cx: &mut Context<Self>) {
        // Menus that come with the list still say what is usual
        let order = self.nodes().find_map(|node| order_of(node, token));
        let mut side = vec![];
        if let Some(mut list) = response.into_sections() {
            side = std::mem::take(&mut self.side);
            // The list of a playlist has its menu in itself
            let brings_own =
                list.contents.iter().any(|it| matches!(it, Renderer::MusicPlaylistShelfRenderer(shelf) if shelf.header.is_some()));
            let filters = |node: &&Renderer| matches!(node, Renderer::ChipCloudRenderer(_) | Renderer::MusicSideAlignedItemRenderer(_));
            let filters = self.nodes().find(filters).cloned();
            list.header = list.header.or_else(|| {
                let mut filters = filters.filter(|_| !brings_own)?;
                select(&mut filters, token);
                Some(filters)
            });
            response.contents = Some(Renderer::SectionListRenderer(Box::new(list)));
        }
        let (title, backdrop) = (self.title.clone(), self.backdrop_url.clone());
        self.replace_beside(side, response, cx);
        if let Some(order) = order {
            for block in &mut self.blocks {
                if let Body::Node(node) = &mut block.body
                    && let Some(node) = Rc::get_mut(node)
                {
                    mark_order(node, &order);
                }
            }
        }
        self.title = self.title.take().or(title);
        if self.backdrop_url.is_none() {
            self.set_backdrop(backdrop, cx);
        }
    }
    fn set_backdrop(&mut self, url: Option<String>, cx: &mut Context<Self>) {
        if url == self.backdrop_url {
            return;
        }
        self.backdrop = None;
        self.backdrop_url = url.clone();
        let Some(url) = url else { return };
        let (picture, svg) = (stores(cx).api.picture(url.clone()), cx.svg_renderer());
        self._tasks = vec![cx.spawn(async move |this, cx| {
            let work = async move { blurred(&picture.await?, &svg) };
            let made: Result<_> = cx.background_spawn(work).await;
            let _ = this.update(cx, |this, cx| match made {
                Ok(picture) if this.backdrop_url.as_deref() == Some(&url) => {
                    this.backdrop = Some(picture);
                    cx.notify();
                }
                Ok(_) => {}
                Err(error) => tracing::debug!("No backdrop: {error:#}"),
            });
        })];
    }

    fn load_more(&mut self, id: usize, cx: &mut Context<Self>) {
        let more = self.blocks.iter_mut().find(|block| block.id == id);
        let Some(Block { body: Body::More(more), .. }) = more else { return };
        if more.state == Loading::Busy {
            return;
        }
        more.state = Loading::Busy;
        let endpoint = if more.search { "search" } else { "browse" };
        let (api, body) = (&stores(cx).api, json!({ "continuation": more.token }));
        let answer = match self.setting {
            Setting::Window { visit, .. } => api.post_page(endpoint, body, visit),
            Setting::Panel => api.post(endpoint, body),
        };
        let revision = self.revision;
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if this.revision == revision {
                    this.append(id, answer, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn append(&mut self, id: usize, answer: Result<PageResponse>, cx: &mut Context<Self>) {
        let Some(at) = self.blocks.iter().position(|block| block.id == id) else { return };
        let Body::More(more) = &mut self.blocks[at].body else { return };
        cx.notify();
        let Ok(answer) = answer else {
            more.state = Loading::Failed;
            return;
        };
        let continues = more.continues;
        let section_gap = if self.setting == Setting::Panel { 40. } else { 56. };
        let mut flattener = Flattener { next_id: &mut self.next_id, blocks: vec![], gap: 0., section_gap, search: more.search };
        let mut part = answer.into_next_part();
        if let Continues::Grid(_) = continues
            && let Some(Block { body: Body::Grid { items, .. }, .. }) = at.checked_sub(1).map(|before| &mut self.blocks[before])
            && let Some(items) = Rc::get_mut(items)
        {
            // Its last row may still have room
            items.extend(part.items.drain(..).map(Item::from));
        }
        if continues == Continues::Sections {
            flattener.gap = section_gap;
        }
        flattener.part(part, continues);
        let blocks = flattener.blocks;
        self.blocks.splice(at..=at, blocks);
        if let Some(frame) = self.frame {
            self.make_lines(&frame);
        }
    }

    fn frame(&self, metrics: Metrics) -> Frame {
        let Metrics { width, guide, gutter, player_bar, .. } = metrics;
        match self.setting {
            Setting::Panel => Frame { metrics, left: 0., width: super::player_page::side_width(&metrics), top: 16., bottom: 24. },
            Setting::Window { search, .. } => {
                let bottom = player_bar + 48.;
                let gutter = if search { metrics.search_gutter() } else { gutter };
                let (mut left, mut right) = (guide + gutter, gutter);
                if !self.side.is_empty() && !metrics.narrow() {
                    if width >= 1150. {
                        (left, right) = (guide + 68., 52.);
                    }
                    left += SIDE + SIDE_GAP;
                }
                let artist = matches!(self.blocks.first().map(|b| &b.body), Some(Body::Node(n)) if matches!(**n, Renderer::MusicImmersiveHeaderRenderer(_)));
                let top = if artist { 0. } else { TOP_BAR + if search { 6. } else { 46. } };
                Frame { metrics, left, width: width - left - right, top, bottom }
            }
        }
    }
    /// Keeps the lines that are still the same, and with them the scroll position.
    fn make_lines(&mut self, frame: &Frame) {
        // Too narrow for two columns, the header comes first
        let above = self.side.iter().filter(|_| self.is_one_column(&frame.metrics));
        let mut lines: Vec<_> = above.map(|block| Line { block: block.id, cells: None }).collect();
        for block in &self.blocks {
            match &block.body {
                Body::Grid { kind, items } => {
                    let (count, ..) = columns(*kind, frame.width, &frame.metrics);
                    let rows = (0..items.len()).step_by(count).map(|start| start..(start + count).min(items.len()));
                    lines.extend(rows.map(|cells| Line { block: block.id, cells: Some(cells) }));
                }
                _ => lines.push(Line { block: block.id, cells: None }),
            }
        }
        let same = self.lines.iter().zip(&lines).take_while(|(old, new)| old == new).count();
        // The one before may have been the last, which has room for the player bar below it
        let same = same.saturating_sub(1);
        self.list.splice(same..self.lines.len(), lines.len() - same);
        self.lines = lines;
    }

    fn is_one_column(&self, metrics: &Metrics) -> bool {
        !self.side.is_empty() && metrics.narrow()
    }
    fn block(&self, id: usize) -> Option<&Block> {
        self.side.iter().chain(&self.blocks).find(|block| block.id == id)
    }

    fn line(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (Some(line), Some(frame)) = (self.lines.get(index).cloned(), self.frame) else { return div().into_any_element() };
        let last = index + 1 == self.lines.len();
        let Some(block) = self.block(line.block) else { return div().into_any_element() };
        let starts = line.cells.as_ref().is_none_or(|cells| cells.start == 0);
        let heads = self.side.iter().any(|side| side.id == block.id);
        let follows = index > 0 && index == self.side.len() && self.is_one_column(&frame.metrics);
        let gap = if follows {
            32.
        } else if starts {
            block.gap
        } else {
            0.
        };
        let full = index == 0 && frame.top == 0.;
        let (id, more) = (block.id, matches!(block.body, Body::More(_)));
        if more {
            self.near_end(id, cx);
        }
        let frame = if heads {
            Frame { left: frame.left + (frame.width - SIDE_ALONE).max(0.) / 2., width: frame.width.min(SIDE_ALONE), ..frame }
        } else {
            frame
        };
        let (body, id) = self.draw(id, line.cells.clone(), &frame, window, cx);
        let above = if index == 0 { frame.top + gap.min(0.) } else { gap.max(0.) };
        div()
            .id(("line", id))
            .w_full()
            .pt(u(above))
            .when(!full, |this| this.pl(u(frame.left)))
            .when(last, |this| this.pb(u(frame.bottom)))
            .child(div().id(("part", line.cells.map_or(0, |cells| cells.start))).when(!full, |this| this.w(u(frame.width))).child(body))
            .into_any_element()
    }
    fn near_end(&mut self, id: usize, cx: &mut Context<Self>) {
        let idle = self.blocks.iter().any(|block| block.id == id && matches!(&block.body, Body::More(more) if more.state == Loading::Idle));
        if idle {
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, cx| this.load_more(id, cx));
            });
        }
    }

    fn draw(
        &self,
        id: usize,
        cells: Option<Range<usize>>,
        frame: &Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, usize) {
        let Some(block) = self.block(id) else { return (div().into_any_element(), id) };
        let env = Env { width: frame.width, metrics: frame.metrics, chip_height: 36. };
        let height = if self.side.is_empty() { 64. } else { 76. };
        let element = match &block.body {
            Body::Node(data) => {
                let library = matches!(**data, Renderer::MusicSideAlignedItemRenderer(_));
                let env = Env { chip_height: if library { 32. } else { 36. }, ..env };
                node(("node", id), data, env, window, cx).unwrap_or_else(|| div().into_any_element())
            }
            Body::Heading(text) => div().display(24.).child(rich("heading", [text])).into_any_element(),
            Body::Row { data, stacked } => {
                let look = RowLook { width: frame.width, height, stacked: *stacked };
                row(("row", id), data, look)
            }
            Body::Carousel(carousel) => self.carousel(carousel, frame, window, cx),
            Body::Grid { kind, items } => {
                let (_, width, gap) = columns(*kind, frame.width, &frame.metrics);
                let between = match kind {
                    GridKind::Covers => 32.,
                    GridKind::Small => 40.,
                    GridKind::Buttons => 16.,
                };
                let cells = cells.unwrap_or(0..0);
                let starts = cells.start == 0;
                let drawn: Vec<_> = cells.map(|i| draw_item(i, &items[i], width, env, window, cx)).collect();
                let row = div().flex().items_start().gap(u(gap)).when(!starts, |this| this.pt(u(between)));
                row.when(*kind == GridKind::Small, |this| this.text_sm()).children(drawn).into_any_element()
            }
            Body::Button(text, endpoint) => more_pill("more", text, endpoint, cx),
            Body::More(more) if more.state == Loading::Failed => {
                let retry = text_pill("retry", Pill::Filled, "Couldn’t load more. Try again", cx);
                let retry = retry.on_click(cx.listener(move |this, _, _, cx| this.load_more(id, cx)));
                div().flex().pt_6().child(retry).into_any_element()
            }
            Body::More(_) => div().h(px(1.)).into_any_element(),
        };
        (element, id)
    }

    fn carousel(&self, data: &Rc<Carousel>, frame: &Frame, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let width = frame.width;
        let env = Env { width, metrics: frame.metrics, chip_height: 36. };
        let step = |steps: &[(f32, usize)], narrowest: usize| steps.iter().find(|(from, _)| width >= *from).map_or(narrowest, |(_, n)| *n);
        let (count, gap) = match data.items.first() {
            Some(Item::Other(data)) if matches!(**data, Renderer::MusicMultiRowListItemRenderer(_)) => {
                (step(&[(1240., 3), (760., 2)], 1), 24.)
            }
            Some(Item::Row(_)) => (step(&[(1480., 4), (936., 3), (560., 2)], 1), 24.),
            Some(Item::Button(_)) => (step(&[(1240., 6), (936., 5), (760., 4), (560., 3)], 2), 16.),
            _ => (step(&[(1480., 8), (1240., 7), (936., 6), (760., 5), (560., 4)], 3), 24.),
        };
        // Next to nothing else, a single column still shows that there is more
        let (column, gap) = if count == 1 { (width * 0.88, gap) } else { spread(width, count, gap) };
        let all = data.items.len().div_ceil(data.per_column);
        let whole = all as f32 * (column + gap) - gap;
        let scrolled = -data.scroll.offset().x.as_f32();
        let (at_start, at_end) = (scrolled <= 2., scrolled + width >= whole - 2.);

        let env = Env { width: column, ..env };
        let buttons = matches!(data.items.first(), Some(Item::Button(_)));
        let shown: Vec<_> = data
            .items
            .chunks(data.per_column)
            .enumerate()
            .map(|(at, items)| {
                let items: Vec<_> =
                    items.iter().enumerate().map(|(i, item)| draw_item(at * data.per_column + i, item, column, env, window, cx)).collect();
                div().flex().flex_col().flex_none().w(u(column)).when(buttons, |this| this.gap_4()).children(items)
            })
            .collect();

        let cramped = !self.side.is_empty() || frame.metrics.narrow();
        let small = cramped || matches!(self.setting, Setting::Panel | Setting::Window { search: true, .. });
        let large = if small { 24. } else { 34. };
        let header = data.header.as_deref();
        let strapline = header.and_then(|h| h.strapline.as_ref()).map(|text| rich("strapline", [text]));
        let title = header.map(|h| rich("title", [&h.title]));
        let art = header.and_then(|h| h.thumbnail.as_deref()).map(|art| {
            let open = art.on_tap.clone();
            div()
                .id("art")
                .size(u(if small { 40. } else { 56. }))
                .flex_none()
                .self_center()
                .when_some(open, |this, open| this.cursor_pointer().on_click(move |_, window, cx| dispatch(&open, None, window, cx)))
                .child(thumbnail(art, 4., cx))
        });
        let more = header.and_then(|h| h.more_content_button.as_ref()).and_then(|data| button("all", data, cx));
        let arrow = |id: &'static str, kind: &'static str, label: &'static str, off: bool, direction: f32| {
            let scroll = data.scroll.clone();
            let look = Round::of(36., 24.);
            let arrow = round(id, kind, label, look, cx).border_1().border_color(theme.secondary_hover);
            disabled(arrow, off).on_click(cx.listener(move |_, _, _, cx| {
                let far = whole - width;
                glide(&scroll, (scrolled + direction * width * 0.85).clamp(0., far), cx);
            }))
        };
        let arrows = (whole > width + 2.).then(|| {
            let back = arrow("back", "CHEVRON_LEFT", "Scroll back", at_start, -1.);
            let forward = arrow("forward", "CHEVRON_RIGHT", "Scroll forward", at_end, 1.);
            div().flex().flex_none().gap_4().child(back).child(forward)
        });
        div()
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_4()
                    .mb_4()
                    .children(art)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .children(strapline.map(|text| div().mb(u(2.)).text_color(theme.muted_foreground).child(text)))
                            .children(title.map(|title| div().display(large).truncate().child(title))),
                    )
                    .children(more)
                    .children(arrows),
            )
            .child(
                div()
                    .id("track")
                    .flex()
                    .items_start()
                    .gap(u(gap))
                    .w(u(width))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&data.scroll)
                    .children(shown),
            )
            .into_any_element()
    }

    /// The left column stays in view while the right one scrolls.
    fn beside(&self, frame: &Frame, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.side.is_empty() || frame.metrics.narrow() {
            return None;
        }
        let env = Env { width: SIDE, metrics: frame.metrics, chip_height: 36. };
        let parts: Vec<_> = self
            .side
            .iter()
            .filter_map(|block| match &block.body {
                Body::Node(data) => node(("side", block.id), data, env, window, cx),
                _ => None,
            })
            .collect();
        Some(div().flex().flex_col().children(parts).into_any_element())
    }

    fn backdrop(&self, metrics: &Metrics, page: gpui_kit::Hsla) -> Option<AnyElement> {
        let picture = self.backdrop.clone()?;
        let scrolled = self.scrolled();
        if scrolled > BACKDROP {
            return None;
        }
        let fade = linear_gradient(180., linear_color_stop(page.opacity(0.), 0.), linear_color_stop(page, 1.));
        Some(
            div()
                .absolute()
                .top(px(-scrolled))
                .left_0()
                .w(u(metrics.width))
                .h(px(BACKDROP))
                .overflow_hidden()
                .child(img(picture).size_full().object_fit(ObjectFit::Cover).opacity(0.35))
                .child(div().absolute().inset_0().bg(fade))
                .into_any_element(),
        )
    }
}

fn draw_item(index: usize, item: &Item, width: f32, env: Env, window: &mut Window, cx: &mut App) -> AnyElement {
    match item {
        Item::Card(data) => card(("item", index), data, width),
        Item::Row(data) => row(("item", index), data, RowLook { width, height: 64., stacked: false }),
        Item::Button(data) => navigation_button(("item", index), data, width, cx),
        Item::Other(data) => node(("item", index), data, env, window, cx).unwrap_or_else(|| div().into_any_element()),
    }
}

/// Scrolls sideways with a short movement.
fn glide(scroll: &ScrollHandle, to: f32, cx: &mut Context<Page>) {
    const STEPS: i32 = 15;
    let (scroll, from) = (scroll.clone(), -scroll.offset().x.as_f32());
    let steps = if gpui_kit::component::Theme::global(cx).motion_tokens().duration_normal.is_zero() { 1 } else { STEPS };
    cx.spawn(async move |this, cx| {
        for step in 1..=steps {
            let t = 1. - (1. - step as f32 / steps as f32).powi(3);
            scroll.set_offset(point(px(-(from + (to - from) * t)), px(0.)));
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
            cx.background_executor().timer(Duration::from_millis(16)).await;
        }
    })
    .detach();
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let metrics = Metrics::of(window, cx);
        let frame = self.frame(metrics);
        if self.frame != Some(frame) {
            // Every line is of another size now
            self.frame = Some(frame);
            self.make_lines(&frame);
            self.list.remeasure();
            if let Some(position) = self.awaited.take() {
                self.scroll_to(&position);
            }
        }
        if self.list.logical_scroll_top().item_ix == 0 {
            self.skipped = false;
        }
        let panel = self.setting == Setting::Panel;
        let side = self.beside(&frame, window, cx);
        let scrolled = self.scrolled();
        let beside = side.map(|side| {
            // Sticks a little below the top bar
            let top = (frame.top - scrolled).max(TOP_BAR + 24.);
            let left = frame.left - SIDE - SIDE_GAP;
            let height = (metrics.height - top - metrics.player_bar - 16.).max(0.);
            let column = div().id("side").w(u(SIDE)).max_h(u(height)).overflow_y_scroll().child(side);
            div().absolute().top(u(top)).left(u(left)).child(column)
        });
        div()
            .image_cache(retain_all("pictures"))
            .id("page")
            .test_support()
            .relative()
            .size_full()
            .when(!panel, |this| this.bg(theme.background))
            .font_weight(FontWeight::NORMAL)
            .children(self.backdrop(&metrics, theme.background))
            .child(list(self.list.clone(), cx.processor(Self::line)).size_full())
            .children(beside)
            .vertical_scrollbar(&self.list)
    }
}

/// A channel with a wide picture looks like an artist.
fn with_banner(header: Renderer) -> Renderer {
    match header {
        Renderer::MusicVisualHeaderRenderer(data) if data.thumbnail.is_some() => {
            let share = data.menu.as_ref().and_then(|menu| {
                menu.top_level_buttons.iter().find_map(|button| match button {
                    Renderer::ButtonRenderer(button) => button.action().cloned(),
                    _ => None,
                })
            });
            Renderer::MusicImmersiveHeaderRenderer(Box::new(MusicImmersiveHeaderRenderer {
                title: data.title,
                thumbnail: data.thumbnail,
                subscription_button: data.subscription_button,
                menu: data.menu,
                share_endpoint: share,
                ..Default::default()
            }))
        }
        other => other,
    }
}
/// Marks what was chosen among filters and orders that came before that.
fn select(filters: &mut Renderer, token: &str) {
    let chosen = |endpoint: &Option<Endpoint>| matches!(endpoint, Some(Endpoint::ReloadSections(own)) if own == token);
    match filters {
        Renderer::ChipCloudRenderer(cloud) => {
            // An order leaves the filter as it is
            let mine = |chip: &Only<ChipCloudChipRenderer>| chosen(&chip.navigation_endpoint) || chosen(&chip.on_deselected_command);
            if cloud.chips.iter().any(mine) {
                cloud.chips.iter_mut().for_each(|chip| chip.0.is_selected = !chip.is_selected && chosen(&chip.navigation_endpoint));
            }
        }
        Renderer::MusicSideAlignedItemRenderer(sides) => {
            sides.start_items.iter_mut().chain(&mut sides.end_items).for_each(|item| select(item, token));
        }
        Renderer::MusicSortFilterButtonRenderer(sort) => {
            let title = sort.menu.options.iter().find_map(|option| match option {
                Renderer::MusicMultiSelectMenuItemRenderer(option) if chosen(&option.selected_command) => Some(option.title.clone()),
                _ => None,
            });
            if let Some(title) = title {
                sort.title = title;
            }
        }
        _ => {}
    }
}
/// What the list is ordered by after asking for it with `token`, as a menu on the page calls it.
fn order_of(node: &Renderer, token: &str) -> Option<String> {
    match node {
        Renderer::MusicSideAlignedItemRenderer(sides) => {
            sides.start_items.iter().chain(&sides.end_items).find_map(|it| order_of(it, token))
        }
        Renderer::SortFilterSubMenuRenderer(sort) => {
            let mut options = sort.sub_menu_items.iter();
            let chosen = options.find(|it| matches!(&it.navigation_endpoint, Some(Endpoint::ReloadSections(own)) if own == token));
            chosen.map(|option| option.title.clone())
        }
        _ => None,
    }
}
fn mark_order(node: &mut Renderer, order: &str) {
    match node {
        Renderer::MusicSideAlignedItemRenderer(sides) => {
            sides.start_items.iter_mut().chain(&mut sides.end_items).for_each(|it| mark_order(it, order));
        }
        Renderer::SortFilterSubMenuRenderer(sort) if sort.sub_menu_items.iter().any(|option| option.title == order) => {
            sort.sub_menu_items.iter_mut().for_each(|option| option.selected = option.title == order);
        }
        _ => {}
    }
}
fn title_of(page: &PageResponse) -> Option<String> {
    if let Some(Renderer::MusicImmersiveHeaderRenderer(header)) = &page.header {
        return Some(header.title.plain());
    }
    let Some(Renderer::TwoColumnBrowseResultsRenderer(root)) = &page.contents else { return None };
    match root.tabs.first()?.content.as_ref()? {
        Renderer::SectionListRenderer(list) => match list.contents.first()? {
            Renderer::MusicResponsiveHeaderRenderer(header) => Some(header.title.plain()),
            _ => None,
        },
        _ => None,
    }
}

pub fn fetch(place: &Place, cx: &App) -> futures::future::BoxFuture<'static, Result<PageResponse>> {
    let (endpoint, body): (_, Value) = place.request();
    stores(cx).api.post(endpoint, body)
}
pub fn waiting(cx: &App) -> AnyElement {
    div().flex().justify_center().py_12().child(spinner(cx)).into_any_element()
}
pub fn absent(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    nothing_here(text, cx).into_any_element()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_menu_shows_the_order_that_was_chosen() {
        // With each answer the tokens are other ones
        let menu = |token: &str| -> Renderer {
            let endpoint =
                json!({ "browseSectionListReloadEndpoint": { "continuation": { "reloadContinuationData": { "continuation": token } } } });
            let options = json!([{ "title": "Usual", "selected": true }, { "title": "Newest", "navigationEndpoint": endpoint }]);
            let menu = json!({ "sortFilterSubMenuRenderer": { "subMenuItems": options } });
            serde_json::from_value(json!({ "musicSideAlignedItemRenderer": { "startItems": [menu] } })).unwrap()
        };
        let (before, mut after) = (menu("a"), menu("b"));
        assert_eq!(order_of(&before, "other"), None);
        mark_order(&mut after, &order_of(&before, "a").unwrap());
        let Renderer::MusicSideAlignedItemRenderer(sides) = after else { panic!() };
        let Renderer::SortFilterSubMenuRenderer(sort) = &sides.start_items[0] else { panic!() };
        assert_eq!(sort.sub_menu_items.iter().map(|option| option.selected).collect::<Vec<_>>(), [false, true]);
    }
}
