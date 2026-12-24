/**
 * Hand-written types for the subset of the InnerTube (YouTube Music) response format used here.
 * Shapes follow what music.youtube.com returns to its WEB_REMIX client.
 */

// ── Leaves ────────────────────────────────────────────────────────────────

export interface Run { text: string; bold?: boolean; navigationEndpoint?: Endpoint }
export interface Text { runs?: Run[]; simpleText?: string }
export interface Icon { iconType: string }
export interface Thumbnail { url: string; width?: number; height?: number }
export interface ThumbnailList { thumbnails: Thumbnail[] }
export interface Accessibility { accessibilityData: { label: string } }

// ── Endpoints: what the client should do on click ─────────────────────────

export type PageType =
  | 'MUSIC_PAGE_TYPE_PLAYLIST'
  | 'MUSIC_PAGE_TYPE_ALBUM'
  | 'MUSIC_PAGE_TYPE_ARTIST';

export interface BrowseEndpoint {
  browseId: string;
  params?: string;
  browseEndpointContextSupportedConfigs?: { browseEndpointContextMusicConfig: { pageType: PageType | (string & {}) } };
}
export interface SearchEndpoint { query: string; params?: string }
export interface WatchEndpoint { videoId?: string; playlistId?: string; params?: string; index?: number }
export interface WatchPlaylistEndpoint { playlistId: string; params?: string }

/** An object holding one `*Endpoint` key. The real format has dozens; unknown ones stay reachable by index. */
export interface Endpoint {
  browseEndpoint?: BrowseEndpoint;
  searchEndpoint?: SearchEndpoint;
  watchEndpoint?: WatchEndpoint;
  watchPlaylistEndpoint?: WatchPlaylistEndpoint;
  urlEndpoint?: { url: string };
  [key: string]: unknown;
}

// ── Renderers ─────────────────────────────────────────────────────────────

export interface NextContinuation { nextContinuationData: { continuation: string } }

export interface RendererMap {
  // Page roots
  singleColumnBrowseResultsRenderer: { tabs: Node<'tabRenderer'>[] };
  twoColumnBrowseResultsRenderer: {
    tabs: Node<'tabRenderer'>[];
    secondaryContents?: Node<'sectionListRenderer'>;
  };
  tabbedSearchResultsRenderer: { tabs: Node<'tabRenderer'>[] };
  tabRenderer: { title?: string; selected?: boolean; endpoint?: Endpoint; content?: RendererNode };

  // Containers
  sectionListRenderer: {
    contents?: RendererNode[];
    header?: RendererNode;
    continuations?: NextContinuation[];
  };
  musicCarouselShelfRenderer: {
    header?: Node<'musicCarouselShelfBasicHeaderRenderer'>;
    contents: RendererNode[];
    itemSize?: string;
    /** A numeric string in real responses. */
    numItemsPerColumn?: string;
  };
  musicCarouselShelfBasicHeaderRenderer: {
    title: Text;
    strapline?: Text;
    headerStyle?: string;
    thumbnail?: Node<'musicThumbnailRenderer'>;
    moreContentButton?: Node<'buttonRenderer'>;
  };
  musicShelfRenderer: {
    title?: Text;
    contents?: RendererNode[];
    bottomText?: Text;
    bottomEndpoint?: Endpoint;
  };
  musicPlaylistShelfRenderer: {
    playlistId: string;
    contents: RendererNode[];
    collapsedItemCount?: number;
  };
  itemSectionRenderer: { contents: RendererNode[] };
  gridRenderer: { header?: RendererNode; items: RendererNode[] };
  gridHeaderRenderer: { title: Text };
  chipCloudRenderer: { chips: Node<'chipCloudChipRenderer'>[]; horizontalScrollable?: boolean };

  // Items
  chipCloudChipRenderer: {
    text?: Text;
    style?: { styleType: string };
    isSelected?: boolean;
    navigationEndpoint?: Endpoint;
    onDeselectedCommand?: Endpoint;
  };
  musicTwoRowItemRenderer: {
    thumbnailRenderer: Node<'musicThumbnailRenderer'>;
    aspectRatio?: string;
    title: Text;
    subtitle?: Text;
    navigationEndpoint?: Endpoint;
    thumbnailOverlay?: Node<'musicItemThumbnailOverlayRenderer'>;
  };
  musicResponsiveListItemRenderer: {
    thumbnail?: Node<'musicThumbnailRenderer'>;
    overlay?: Node<'musicItemThumbnailOverlayRenderer'>;
    index?: Text;
    flexColumns: Node<'musicResponsiveListItemFlexColumnRenderer'>[];
    fixedColumns?: Node<'musicResponsiveListItemFixedColumnRenderer'>[];
    playlistItemData?: { videoId: string; playlistSetVideoId?: string };
    navigationEndpoint?: Endpoint;
  };
  musicResponsiveListItemFlexColumnRenderer: { text?: Text; displayPriority?: string };
  musicResponsiveListItemFixedColumnRenderer: { text?: Text; displayPriority?: string; size?: string };
  musicCardShelfRenderer: {
    thumbnail: Node<'musicThumbnailRenderer'>;
    title: Text;
    subtitle?: Text;
    header?: RendererNode;
    contents?: RendererNode[];
    buttons?: Node<'buttonRenderer'>[];
    onTap?: Endpoint;
  };
  musicNavigationButtonRenderer: {
    buttonText: Text;
    /** ARGB integer. */
    solid?: { leftStripeColor: number };
    iconStyle?: { icon: Icon };
    clickCommand: Endpoint;
  };

  // Headers and text blocks
  musicResponsiveHeaderRenderer: {
    thumbnail?: Node<'musicThumbnailRenderer'>;
    title: Text;
    subtitle?: Text;
    secondSubtitle?: Text;
    straplineTextOne?: Text;
    description?: Node<'musicDescriptionShelfRenderer'>;
    buttons?: RendererNode[];
    facepile?: { avatarStackViewModel: { text?: { content: string } } };
  };
  musicImmersiveHeaderRenderer: {
    title: Text;
    description?: Text;
    thumbnail?: Node<'musicThumbnailRenderer'>;
    playButton?: Node<'buttonRenderer'>;
    startRadioButton?: Node<'buttonRenderer'>;
    monthlyListenerCount?: Text;
  };
  musicDescriptionShelfRenderer: { header?: Text; subheader?: Text; description: Text };
  musicTastebuilderShelfRenderer: {
    thumbnail?: Node<'musicTastebuilderShelfThumbnailRenderer'>;
    primaryText: Text;
    secondaryText?: Text;
    actionButton?: Node<'buttonRenderer'>;
  };
  musicTastebuilderShelfThumbnailRenderer: { thumbnail: ThumbnailList };
  messageRenderer: { text?: Text; subtext?: RendererNode; button?: Node<'buttonRenderer'> };

  // Atoms
  musicThumbnailRenderer: { thumbnail: ThumbnailList; thumbnailCrop?: string; thumbnailScale?: string };
  musicItemThumbnailOverlayRenderer: {
    content: Node<'musicPlayButtonRenderer'>;
    contentPosition?: string;
    displayStyle?: string;
  };
  musicPlayButtonRenderer: {
    playNavigationEndpoint?: Endpoint;
    playIcon?: Icon;
    pauseIcon?: Icon;
    accessibilityPlayData?: Accessibility;
    accessibilityPauseData?: Accessibility;
  };
  buttonRenderer: {
    style?: string;
    text?: Text;
    icon?: Icon;
    isDisabled?: boolean;
    navigationEndpoint?: Endpoint;
    command?: Endpoint;
  };
  toggleButtonRenderer: {
    isToggled?: boolean;
    defaultIcon?: Icon;
    toggledIcon?: Icon;
    defaultText?: Text;
    toggledText?: Text;
    defaultNavigationEndpoint?: Endpoint;
  };

  // Guide (sidebar)
  guideSectionRenderer: { items: Node<'guideEntryRenderer'>[] };
  guideEntryRenderer: { navigationEndpoint: Endpoint; icon: Icon; formattedTitle: Text; isPrimary?: boolean };
  guideSigninPromoRenderer: { descriptiveText: Text; actionText?: Text; signInButton: Node<'buttonRenderer'> };

  // Search suggestions
  searchSuggestionsSectionRenderer: { contents: RendererNode[] };
  searchSuggestionRenderer: { suggestion: Text; navigationEndpoint: Endpoint; icon?: Icon };

  // Watch-next (queue)
  singleColumnMusicWatchNextResultsRenderer: {
    tabbedRenderer: { watchNextTabbedResultsRenderer: { tabs: Node<'tabRenderer'>[] } };
  };
  musicQueueRenderer: {
    content?: Node<'playlistPanelRenderer'>;
    header?: Node<'musicQueueHeaderRenderer'>;
  };
  musicQueueHeaderRenderer: { title: Text; subtitle?: Text };
  playlistPanelRenderer: { playlistId?: string; isInfinite?: boolean; contents: RendererNode[] };
  playlistPanelVideoRenderer: {
    videoId: string;
    title: Text;
    longBylineText?: Text;
    shortBylineText?: Text;
    thumbnail: ThumbnailList;
    lengthText?: Text;
    selected?: boolean;
    navigationEndpoint?: Endpoint;
  };
}

export type RendererKey = keyof RendererMap;
/** An object with exactly one key naming the renderer, e.g. `{ musicShelfRenderer: {...} }`. */
export type Node<K extends RendererKey> = { [P in K]: RendererMap[P] };
export type RendererNode = { [K in RendererKey]: Node<K> }[RendererKey];

// ── Responses ─────────────────────────────────────────────────────────────

export interface Envelope { responseContext?: unknown; trackingParams?: string }

export interface GuideResponse extends Envelope { items: RendererNode[] }
export interface BrowseResponse extends Envelope {
  contents?: RendererNode;
  header?: RendererNode;
  background?: Node<'musicThumbnailRenderer'>;
  continuationContents?: {
    sectionListContinuation?: { contents: RendererNode[]; continuations?: NextContinuation[] };
  };
}
export interface SearchResponse extends Envelope { contents: RendererNode }
export interface SuggestionsResponse extends Envelope { contents?: Node<'searchSuggestionsSectionRenderer'>[] }
export interface NextResponse extends Envelope { contents: RendererNode; currentVideoEndpoint?: Endpoint }
export interface ErrorResponse { error: { code: number; message: string; status: string } }

// ── Requests ──────────────────────────────────────────────────────────────

export interface ApiMap {
  guide: { request: Record<string, never>; response: GuideResponse };
  browse: { request: { browseId?: string; params?: string; continuation?: string }; response: BrowseResponse };
  search: { request: { query: string; params?: string }; response: SearchResponse };
  next: { request: WatchEndpoint; response: NextResponse };
  'music/get_search_suggestions': { request: { input: string }; response: SuggestionsResponse };
}
export type ApiEndpoint = keyof ApiMap;
export type Source = 'catalog' | 'fixtures';
