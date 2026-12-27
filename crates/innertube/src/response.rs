use std::collections::BTreeMap;

use serde_json::Value;

use crate::{
    AddToPlaylistRenderer, ChipCloudRenderer, DismissableDialogRenderer, Endpoint, GridRenderer, MusicPlaylistShelfRenderer,
    MusicQueueHeaderRenderer, MusicQueueRenderer, MusicShelfRenderer, MusicThumbnailRenderer, Only, PlaylistPanelRenderer, Renderer,
    SearchSuggestionsSectionRenderer, SectionListRenderer, TabRenderer, lenient::data,
};

data! {
    GuideResponse { items: Vec<Renderer> }
    /// Of `browse` and `search`. The next page of a list comes in either of two forms.
    PageResponse {
        contents: Option<Renderer>, header: Option<Renderer>, background: Option<Only<MusicThumbnailRenderer>>,
        /// The key says which kind of list.
        continuation_contents: BTreeMap<String, ListPage>, on_response_received_actions: Vec<ReceivedAction>,
    }
    ListPage { contents: Vec<Renderer>, items: Vec<Renderer>, continuations: Vec<crate::Continuation>, header: Option<Renderer> }
    ReceivedAction { append_continuation_items_action: Option<AppendItems>, open_popup_action: Option<PopupAction> }
    PopupAction { popup: Popup }
    Popup { dismissable_dialog_renderer: Option<DismissableDialogRenderer> }
    AppendItems { continuation_items: Vec<Renderer> }
    SuggestionsResponse { contents: Vec<Only<SearchSuggestionsSectionRenderer>> }
    NextResponse { contents: Option<Renderer>, current_video_endpoint: Option<Endpoint>, continuation_contents: Option<NextContents> }
    NextContents { playlist_panel_continuation: Option<PlaylistPanelRenderer> }
    AddToPlaylistResponse { contents: Vec<Only<AddToPlaylistRenderer>> }
    CreatePlaylistResponse { playlist_id: String }
    PlayerResponse { playability_status: PlayabilityStatus, streaming_data: Option<StreamingData> }
    PlayabilityStatus { status: String, reason: Option<String> }
    StreamingData { adaptive_formats: Vec<AudioFormat> }
    AudioFormat {
        mime_type: String, url: Option<String>, content_length: Option<String>, approx_duration_ms: Option<String>,
        /// How far above the common target this is. Players turn louder songs down by it.
        loudness_db: Option<f64>,
    }
    ErrorResponse { error: ApiError }
    ApiError { code: u16, message: String, status: String }
}

/// One part of a list, however it was sent, and how to ask for the part after it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListPart {
    pub items: Vec<Renderer>,
    pub token: Option<String>,
}
impl ListPart {
    pub fn new(mut items: Vec<Renderer>, continuations: &[crate::Continuation]) -> Self {
        // A list can end in a node that only says how to ask for the rest
        let token = match items.pop_if(|last| matches!(last, Renderer::ContinuationItemRenderer(_))) {
            Some(Renderer::ContinuationItemRenderer(last)) => last.continuation_endpoint.into_token(),
            _ => continuations.first().and_then(|c| c.token()).map(Into::into),
        };
        Self { items, token }
    }
}

impl PageResponse {
    /// The words on a page of lyrics, whichever way they came.
    pub fn lyrics(&self) -> Option<String> {
        let words = match self.contents.as_ref()? {
            Renderer::ElementRenderer(element) => element.lyrics()?.plain(),
            Renderer::SectionListRenderer(list) => list.contents.iter().find_map(|section| match section {
                Renderer::MusicDescriptionShelfRenderer(shelf) => Some(shelf.description.plain()),
                _ => None,
            })?,
            _ => return None,
        };
        (!words.trim().is_empty()).then_some(words)
    }
    /// Of a request for other sections on the same page, as filters and orders make. The header and what is beneath it can come apart.
    pub fn into_sections(&mut self) -> Option<SectionListRenderer> {
        let mut parts = std::mem::take(&mut self.continuation_contents);
        let mut list = SectionListRenderer::default();
        let known = parts.len();
        if let Some(page) = parts.remove("sectionListContinuation") {
            list = SectionListRenderer { contents: page.contents, header: page.header, continuations: page.continuations };
        }
        for (kind, ListPage { contents, items, continuations, header }) in parts {
            list.contents.push(match kind.as_str() {
                "gridContinuation" => Renderer::GridRenderer(Box::new(GridRenderer { items, header, continuations, ..Default::default() })),
                "musicPlaylistShelfContinuation" => Renderer::MusicPlaylistShelfRenderer(Box::new(MusicPlaylistShelfRenderer {
                    contents,
                    header,
                    continuations,
                    ..Default::default()
                })),
                _ => Renderer::MusicShelfRenderer(Box::new(MusicShelfRenderer { contents, continuations, ..Default::default() })),
            });
        }
        (known > 0).then_some(list)
    }
    /// The credits of a song.
    pub fn into_dialog(self) -> Option<DismissableDialogRenderer> {
        self.on_response_received_actions.into_iter().find_map(|action| action.open_popup_action?.popup.dismissable_dialog_renderer)
    }
    /// Of a continuation request.
    pub fn into_next_part(self) -> ListPart {
        let part = if let Some(page) = self.continuation_contents.into_values().next() {
            let items = if page.contents.is_empty() { page.items } else { page.contents };
            ListPart::new(items, &page.continuations)
        } else {
            let appended = self.on_response_received_actions.into_iter().find_map(|a| a.append_continuation_items_action);
            ListPart::new(appended.unwrap_or_default().continuation_items, &[])
        };
        // An empty part that leads on would be asked for forever
        if part.items.is_empty() { ListPart::default() } else { part }
    }
}

impl NextResponse {
    pub fn tabs(&self) -> &[Only<TabRenderer>] {
        match &self.contents {
            Some(Renderer::SingleColumnMusicWatchNextResultsRenderer(root)) => {
                &root.tabbed_renderer.watch_next_tabbed_results_renderer.tabs
            }
            _ => &[],
        }
    }
    pub fn queue(&self) -> Option<&MusicQueueRenderer> {
        match self.tabs().first()?.content.as_ref()? {
            Renderer::MusicQueueRenderer(queue) => Some(queue),
            _ => None,
        }
    }
    pub fn panel(&self) -> Option<&PlaylistPanelRenderer> {
        self.queue()?.content.as_deref()
    }
    pub fn queue_header(&self) -> Option<&MusicQueueHeaderRenderer> {
        self.queue()?.header.as_deref()
    }
    pub fn chips(&self) -> Option<&ChipCloudRenderer> {
        self.queue()?.sub_header_chip_cloud.as_deref()
    }
    /// The song these tabs are about.
    pub fn video_id(&self) -> Option<&str> {
        self.current_video_endpoint.as_ref()?.watch()?.video_id.as_deref()
    }
}

/// The link of a share panel.
pub fn share_url(response: &Value) -> Option<&str> {
    let panel = response.pointer("/actions/0/openPopupAction/popup/unifiedSharePanelRenderer/contents")?;
    panel
        .as_array()?
        .iter()
        .find_map(|part| part.pointer("/thirdPartyNetworkSection/copyLinkContainer/copyLinkRenderer/shortUrl")?.as_str())
}
