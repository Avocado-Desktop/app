import type { Endpoint, Node, PageType, Run, Text } from '@sdui/innertube-types';

export const run = (text: string, navigationEndpoint?: Endpoint): Run =>
  navigationEndpoint ? { text, navigationEndpoint } : { text };

/** `text('a', run('b', link))` → `{ runs: [...] }` */
export const text = (...parts: (string | Run)[]): Text => ({ runs: parts.map((p) => (typeof p === 'string' ? run(p) : p)) });

/** Joins parts with the bullet separator, which the real format also sends as its own run. */
export const bullets = (...parts: (string | Run)[]): Text => text(...parts.flatMap((p, i) => (i ? [' • ', p] : [p])));

export const label = (value: string) => ({ accessibilityData: { label: value } });

const PAGE_TYPES: [prefix: string, type: PageType][] = [
  ['VL', 'MUSIC_PAGE_TYPE_PLAYLIST'], ['MPREb', 'MUSIC_PAGE_TYPE_ALBUM'], ['UC', 'MUSIC_PAGE_TYPE_ARTIST'],
  ['MPLYt', 'MUSIC_PAGE_TYPE_TRACK_LYRICS'], ['MPTRt', 'MUSIC_PAGE_TYPE_TRACK_RELATED'],
];
export function browse(browseId: string, params?: string): Endpoint {
  const pageType = PAGE_TYPES.find(([prefix]) => browseId.startsWith(prefix))?.[1];
  return {
    browseEndpoint: {
      browseId,
      ...(params && { params }),
      ...(pageType && { browseEndpointContextSupportedConfigs: { browseEndpointContextMusicConfig: { pageType } } }),
    },
  };
}
export const SHUFFLE = 'wAEB8gECGAE%3D'; // the value YouTube Music itself sends for "shuffle"
export const watch = (videoId: string, playlistId?: string): Endpoint => ({ watchEndpoint: { videoId, ...(playlistId && { playlistId }) } });
export const watchPlaylist = (playlistId: string, params?: string): Endpoint => ({ watchPlaylistEndpoint: { playlistId, ...(params && { params }) } });

export const PINNED: Node<'musicInlineBadgeRenderer'> = { musicInlineBadgeRenderer: { icon: { iconType: 'KEEP' }, accessibilityData: label('Pinned') } };

export const thumbnails = (seed: string) => ({
  thumbnails: [226, 544].map((size) => ({ url: `/img/${encodeURIComponent(seed)}.svg`, width: size, height: size })),
});
export const thumb = (seed: string, circle = false): Node<'musicThumbnailRenderer'> => ({
  musicThumbnailRenderer: {
    thumbnail: thumbnails(seed),
    thumbnailCrop: circle ? 'MUSIC_THUMBNAIL_CROP_CIRCLE' : 'MUSIC_THUMBNAIL_CROP_UNSPECIFIED',
    thumbnailScale: 'MUSIC_THUMBNAIL_SCALE_ASPECT_FILL',
  },
});

export const button = (title: string, navigationEndpoint: Endpoint, iconType?: string, style = 'STYLE_TEXT'): Node<'buttonRenderer'> => ({
  buttonRenderer: { style, text: text(title), ...(iconType && { icon: { iconType } }), navigationEndpoint },
});

export const playButton = (name: string, playNavigationEndpoint: Endpoint): Node<'musicPlayButtonRenderer'> => ({
  musicPlayButtonRenderer: {
    playNavigationEndpoint,
    playIcon: { iconType: 'PLAY_ARROW' },
    pauseIcon: { iconType: 'PAUSE' },
    accessibilityPlayData: label(`Play ${name}`),
    accessibilityPauseData: label(`Pause ${name}`),
  },
});
export const overlay = (name: string, endpoint: Endpoint, position: 'BOTTOM_RIGHT' | 'CENTERED'): Node<'musicItemThumbnailOverlayRenderer'> => ({
  musicItemThumbnailOverlayRenderer: {
    content: playButton(name, endpoint),
    contentPosition: `MUSIC_ITEM_THUMBNAIL_OVERLAY_CONTENT_POSITION_${position}`,
    displayStyle: 'MUSIC_ITEM_THUMBNAIL_OVERLAY_DISPLAY_STYLE_HOVER',
  },
});
