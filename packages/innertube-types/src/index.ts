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
  | 'MUSIC_PAGE_TYPE_ARTIST'
  | 'MUSIC_PAGE_TYPE_TRACK_LYRICS'
  | 'MUSIC_PAGE_TYPE_TRACK_RELATED';

export interface BrowseEndpoint {
  browseId: string;
  params?: string;
  browseEndpointContextSupportedConfigs?: { browseEndpointContextMusicConfig: { pageType: PageType | (string & {}) } };
}
export interface SearchEndpoint { query: string; params?: string }
export interface WatchEndpoint { videoId?: string; playlistId?: string; params?: string; index?: number }
export interface WatchPlaylistEndpoint { playlistId: string; params?: string }

export type LikeStatus = 'LIKE' | 'DISLIKE' | 'INDIFFERENT';
export interface LikeTarget { videoId?: string; playlistId?: string }
export type PlaylistAction =
  | { action: 'ACTION_ADD_VIDEO'; addedVideoId: string }
  | { action: 'ACTION_REMOVE_VIDEO'; removedVideoId: string }
  | { action: 'ACTION_SET_PLAYLIST_NAME'; playlistName: string }
  | { action: 'ACTION_SET_PLAYLIST_DESCRIPTION'; playlistDescription: string };
export interface PlaylistEdit { playlistId: string; actions: PlaylistAction[] }
export interface QueueAddEndpoint {
  queueTarget: LikeTarget;
  queueInsertPosition: 'INSERT_AFTER_CURRENT_VIDEO' | 'INSERT_AT_END' | (string & {});
}

/** An object holding one `*Endpoint` key. The real format has dozens; unknown ones stay reachable by index. */
export interface Endpoint {
  browseEndpoint?: BrowseEndpoint;
  searchEndpoint?: SearchEndpoint;
  watchEndpoint?: WatchEndpoint;
  watchPlaylistEndpoint?: WatchPlaylistEndpoint;
  urlEndpoint?: { url: string };
  likeEndpoint?: { status: LikeStatus; target: LikeTarget };
  subscribeEndpoint?: { channelIds: string[] };
  unsubscribeEndpoint?: { channelIds: string[] };
  queueAddEndpoint?: QueueAddEndpoint;
  removeFromQueueEndpoint?: { videoId?: string };
  queueUpdateCommand?: { fetchContentsCommand?: Endpoint };
  addToPlaylistEndpoint?: LikeTarget;
  playlistEditEndpoint?: PlaylistEdit;
  playlistEditorEndpoint?: { playlistId: string };
  deletePlaylistEndpoint?: { playlistId: string };
  saveQueueToPlaylistCommand?: Record<string, never>;
  createPlaylistEndpoint?: { videoIds?: string[] };
  shareEntityEndpoint?: { serializedShareEntity: string };
  modalEndpoint?: { modal: { modalWithTitleAndButtonRenderer?: { title?: Text; content?: Text; button?: Node<'buttonRenderer'> } } };
  [key: string]: unknown;
}

// ── Renderers ─────────────────────────────────────────────────────────────

export interface NextContinuation { nextContinuationData: { continuation: string } }

export interface PlaylistPanel {
  playlistId?: string;
  isInfinite?: boolean;
  contents: RendererNode[];
  continuations?: { nextRadioContinuationData?: { continuation: string }; nextContinuationData?: { continuation: string } }[];
}

export interface RendererMap {
  // Page roots
  singleColumnBrowseResultsRenderer: { tabs: Node<'tabRenderer'>[] };
  twoColumnBrowseResultsRenderer: {
    tabs: Node<'tabRenderer'>[];
    secondaryContents?: Node<'sectionListRenderer'>;
  };
  tabbedSearchResultsRenderer: { tabs: Node<'tabRenderer'>[] };
  tabRenderer: { title?: string; selected?: boolean; unselectable?: boolean; endpoint?: Endpoint; content?: RendererNode };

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
    continuations?: NextContinuation[];
  };
  musicPlaylistShelfRenderer: {
    playlistId: string;
    contents: RendererNode[];
    header?: RendererNode;
    collapsedItemCount?: number;
    continuations?: NextContinuation[];
  };
  /** Last in a list that has more pages. */
  continuationItemRenderer: { continuationEndpoint?: { continuationCommand?: { token: string } } };
  itemSectionRenderer: { contents: RendererNode[] };
  gridRenderer: { header?: RendererNode; items: RendererNode[]; itemSize?: string; continuations?: NextContinuation[] };
  gridHeaderRenderer: { title: Text };
  chipCloudRenderer: { chips: Node<'chipCloudChipRenderer'>[]; horizontalScrollable?: boolean };

  /** A row with something at each end, such as filters and a sort button. */
  musicSideAlignedItemRenderer: { startItems?: RendererNode[]; endItems?: RendererNode[] };
  musicSortFilterButtonRenderer: { title: Text; icon?: Icon; menu: Node<'musicMultiSelectMenuRenderer'>; accessibility?: Accessibility };
  musicMultiSelectMenuRenderer: { options: Node<'musicMultiSelectMenuItemRenderer'>[] };
  musicMultiSelectMenuItemRenderer: { title: Text; selectedIcon?: Icon; selectedCommand?: Endpoint };
  sortFilterSubMenuRenderer: { icon?: Icon; subMenuItems: { title: string; selected?: boolean; navigationEndpoint?: Endpoint }[]; accessibility?: Accessibility };

  messageSubtextRenderer: { text: Text };
  /** Colours are ARGB integers. */
  textBadgeRenderer: { label: Text; backgroundColor?: number; textColor?: number };

  // Items
  musicInlineBadgeRenderer: { icon: Icon; accessibilityData?: Accessibility };
  chipCloudChipRenderer: {
    text?: Text;
    style?: { styleType: string };
    isSelected?: boolean;
    icon?: Icon;
    navigationEndpoint?: Endpoint;
    onDeselectedCommand?: Endpoint;
  };
  musicTwoRowItemRenderer: {
    thumbnailRenderer: Node<'musicThumbnailRenderer'>;
    aspectRatio?: string;
    title: Text;
    subtitle?: Text;
    subtitleBadges?: Node<'musicInlineBadgeRenderer'>[];
    navigationEndpoint?: Endpoint;
    thumbnailOverlay?: Node<'musicItemThumbnailOverlayRenderer'>;
    menu?: Node<'menuRenderer'>;
  };
  musicResponsiveListItemRenderer: {
    thumbnail?: Node<'musicThumbnailRenderer'>;
    overlay?: Node<'musicItemThumbnailOverlayRenderer'>;
    index?: Text;
    flexColumns: Node<'musicResponsiveListItemFlexColumnRenderer'>[];
    fixedColumns?: Node<'musicResponsiveListItemFixedColumnRenderer'>[];
    badges?: RendererNode[];
    playlistItemData?: { videoId: string; playlistSetVideoId?: string };
    flexColumnDisplayStyle?: string;
    itemHeight?: string;
    menu?: Node<'menuRenderer'>;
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
  musicHeaderRenderer: { title: Text };
  musicImmersiveHeaderRenderer: {
    title: Text;
    description?: Text;
    thumbnail?: Node<'musicThumbnailRenderer'>;
    playButton?: Node<'buttonRenderer'>;
    startRadioButton?: Node<'buttonRenderer'>;
    monthlyListenerCount?: Text;
    subscriptionButton?: Node<'subscribeButtonRenderer'>;
    menu?: Node<'menuRenderer'>;
  };
  musicDescriptionShelfRenderer: {
    header?: Text; subheader?: Text; description: Text; footer?: Text; shelfStyle?: string;
    /** 0 means never collapse; lyrics use it. */
    maxCollapsedLines?: number;
  };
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
    defaultServiceEndpoint?: Endpoint;
    toggledServiceEndpoint?: Endpoint;
  };
  likeButtonRenderer: {
    target: LikeTarget;
    likeStatus: LikeStatus;
    /** Present when signed in: one per status. */
    serviceEndpoints?: Endpoint[];
    /** Present when signed out: both open a sign-in prompt. */
    likeCommand?: Endpoint;
    dislikeNavigationEndpoint?: Endpoint;
  };
  subscribeButtonRenderer: {
    channelId: string;
    subscribed?: boolean;
    subscribedButtonText?: Text;
    unsubscribedButtonText?: Text;
    subscriberCountText?: Text;
    serviceEndpoints?: Endpoint[];
    signInEndpoint?: Endpoint;
  };

  // Overflow menus
  menuRenderer: { items?: RendererNode[]; topLevelButtons?: RendererNode[]; accessibility?: Accessibility };
  menuNavigationItemRenderer: { text: Text; icon?: Icon; navigationEndpoint?: Endpoint };
  menuServiceItemRenderer: { text: Text; icon?: Icon; serviceEndpoint?: Endpoint };
  menuServiceItemDownloadRenderer: { serviceEndpoint?: Endpoint };
  toggleMenuServiceItemRenderer: {
    defaultText: Text; defaultIcon?: Icon; defaultServiceEndpoint?: Endpoint;
    toggledText?: Text; toggledIcon?: Icon; toggledServiceEndpoint?: Endpoint;
    isToggled?: boolean;
  };

  // Guide (sidebar)
  guideSectionRenderer: { items: Node<'guideEntryRenderer'>[]; header?: Node<'guideSectionButtonListHeaderRenderer'> };
  guideSectionButtonListHeaderRenderer: { buttons: Node<'buttonRenderer'>[] };
  guideEntryRenderer: {
    navigationEndpoint: Endpoint;
    formattedTitle: Text;
    icon?: Icon;
    isPrimary?: boolean;
    /** Playlists: who made it, what it is marked with, and how to play it. */
    formattedSubtitle?: Text;
    subtitleBadges?: Node<'musicInlineBadgeRenderer'>[];
    mouseOverButton?: Node<'musicPlayButtonRenderer'>;
  };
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
    subHeaderChipCloud?: Node<'chipCloudRenderer'>;
  };
  musicQueueHeaderRenderer: { title: Text; subtitle?: Text; buttons?: Node<'chipCloudChipRenderer'>[] };
  playlistPanelRenderer: PlaylistPanel;
  /** Ends a finite queue: what Autoplay continues with. */
  automixPreviewVideoRenderer: {
    content: { automixPlaylistVideoRenderer: { navigationEndpoint: Endpoint; automixMode?: string } };
  };
  playlistPanelVideoRenderer: {
    videoId: string;
    title: Text;
    longBylineText?: Text;
    shortBylineText?: Text;
    thumbnail: ThumbnailList;
    lengthText?: Text;
    selected?: boolean;
    navigationEndpoint?: Endpoint;
    menu?: Node<'menuRenderer'>;
  };
}

export type RendererKey = keyof RendererMap;
/** An object with exactly one key naming the renderer, e.g. `{ musicShelfRenderer: {...} }`. */
export type Node<K extends RendererKey> = { [P in K]: RendererMap[P] };
export type RendererNode = { [K in RendererKey]: Node<K> }[RendererKey];

// ── Responses ─────────────────────────────────────────────────────────────

export interface Envelope { responseContext?: unknown; trackingParams?: string }

export interface GuideResponse extends Envelope { items: RendererNode[] }
/** The next page of a list, in either of the two forms the API uses. The key says which kind of list. */
interface Paged extends Envelope {
  continuationContents?: Partial<Record<'sectionListContinuation' | 'musicShelfContinuation' | 'musicPlaylistShelfContinuation' | 'gridContinuation',
    { contents?: RendererNode[]; items?: RendererNode[]; continuations?: NextContinuation[] }>>;
  onResponseReceivedActions?: { appendContinuationItemsAction?: { continuationItems: RendererNode[] } }[];
}
export interface BrowseResponse extends Paged {
  contents?: RendererNode;
  header?: RendererNode;
  background?: Node<'musicThumbnailRenderer'>;
}
export interface SearchResponse extends Paged { contents: RendererNode }
export interface SuggestionsResponse extends Envelope { contents?: Node<'searchSuggestionsSectionRenderer'>[] }
export interface NextResponse extends Envelope {
  contents: RendererNode;
  currentVideoEndpoint?: Endpoint;
  continuationContents?: { playlistPanelContinuation?: PlaylistPanel };
}
export interface QueueResponse extends Envelope { queueDatas: { content: Node<'playlistPanelVideoRenderer'> }[] }
export interface PlaylistOption { playlistAddToOptionRenderer: { playlistId: string; title: Text; shortBylineText?: Text; thumbnail?: ThumbnailList; containsSelectedVideos: 'ALL' | 'NONE' } }
export interface AddToPlaylistResponse extends Envelope { contents: { addToPlaylistRenderer: { playlists: PlaylistOption[] } }[] }
export interface ShareResponse extends Envelope {
  actions: { openPopupAction: { popup: { unifiedSharePanelRenderer: { contents: { thirdPartyNetworkSection: { copyLinkContainer: { copyLinkRenderer: { shortUrl: string } } } }[] } } } }[];
}
export interface AudioFormat {
  itag: number; mimeType: string; bitrate: number;
  /** Missing on real responses, which hold a `signatureCipher` only YouTube's player can use. */
  url?: string;
  contentLength?: string; approxDurationMs?: string; audioQuality?: string; audioSampleRate?: string; audioChannels?: number;
  /** How far above the common target this is. Players turn louder songs down by it. */
  loudnessDb?: number;
  /** Not YouTube's: how much of the song the stream holds, when that is less than all of it. */
  servedDurationMs?: string;
}
export interface PlayerResponse extends Envelope {
  playabilityStatus: { status: 'OK' | 'UNPLAYABLE' | 'ERROR' | 'LOGIN_REQUIRED'; reason?: string };
  streamingData?: { expiresInSeconds: string; adaptiveFormats: AudioFormat[] };
  playerConfig?: { audioConfig?: { loudnessDb?: number } };
  videoDetails?: { videoId: string; title?: string; lengthSeconds?: string; author?: string; thumbnail?: ThumbnailList };
}
export interface StatusResponse extends Envelope { status?: string }
export interface ErrorResponse { error: { code: number; message: string; status: string } }

// ── Requests ──────────────────────────────────────────────────────────────

export interface ApiMap {
  guide: { request: Record<string, never>; response: GuideResponse };
  browse: { request: { browseId?: string; params?: string; continuation?: string }; response: BrowseResponse };
  search: { request: { query?: string; params?: string; continuation?: string }; response: SearchResponse };
  next: { request: WatchEndpoint & { continuation?: string }; response: NextResponse };
  player: { request: { videoId: string }; response: PlayerResponse };
  'music/get_search_suggestions': { request: { input: string }; response: SuggestionsResponse };
  'music/get_queue': { request: { videoIds?: string[]; playlistId?: string }; response: QueueResponse };
  'like/like': { request: { target: LikeTarget }; response: StatusResponse };
  'like/dislike': { request: { target: LikeTarget }; response: StatusResponse };
  'like/removelike': { request: { target: LikeTarget }; response: StatusResponse };
  'subscription/subscribe': { request: { channelIds: string[] }; response: StatusResponse };
  'subscription/unsubscribe': { request: { channelIds: string[] }; response: StatusResponse };
  'playlist/get_add_to_playlist': { request: LikeTarget; response: AddToPlaylistResponse };
  'playlist/create': { request: { title: string; description?: string; videoIds?: string[] }; response: StatusResponse & { playlistId: string } };
  'playlist/delete': { request: { playlistId: string }; response: StatusResponse };
  'browse/edit_playlist': { request: PlaylistEdit; response: StatusResponse };
  'share/get_share_panel': { request: { serializedSharedEntity: string }; response: ShareResponse };
}
export type ApiEndpoint = keyof ApiMap;
export const SOURCES = ['catalog', 'fixtures', 'live'] as const;
export type Source = (typeof SOURCES)[number];
export const isSource = (value: unknown): value is Source => SOURCES.includes(value as Source);
