import type { Endpoint, Node, Run, Text, ThumbnailList } from '@sdui/innertube-types';
import type { Album, Artist, Playlist, Track } from '../catalog/seed.ts';
import { albumMenu, artistMenu, playlistMenu, trackMenu } from './menus.ts';
import { LIKED_ID, ownerOf } from '../library.ts';
import { PINNED, browse, bullets, overlay, run, text, thumb, thumbnails, watch, watchPlaylist } from './atoms.ts';

export const length = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
export const artistRun = (a: Artist): Run => run(a.name, browse(a.id));
export const albumRun = (a: Album): Run => run(a.title, browse(a.id));

/** Ids for generated queues, following YouTube's prefixes. */
export const artistShuffleId = (a: Artist) => `RDAO${a.id}`;
export const radioId = (t: Track) => `RDAMVM${t.videoId}`;

interface CardSpec { menu: Node<'menuRenderer'>; seed: string; title: string; subtitle: Text; open: Endpoint; play?: Endpoint; circle?: boolean; pinned?: boolean }
const card = ({ seed, title, subtitle, open, play, circle, pinned, menu }: CardSpec): Node<'musicTwoRowItemRenderer'> => ({
  musicTwoRowItemRenderer: {
    thumbnailRenderer: thumb(seed, circle),
    aspectRatio: 'MUSIC_TWO_ROW_ITEM_THUMBNAIL_ASPECT_RATIO_SQUARE',
    title: text(run(title, open)),
    subtitle,
    ...(pinned && { subtitleBadges: [PINNED] }),
    navigationEndpoint: open,
    ...(play && { thumbnailOverlay: overlay(title, play, 'BOTTOM_RIGHT') }),
    menu,
  },
});
export const albumCard = (a: Album) => card({
  seed: a.id, title: a.title, subtitle: bullets('Album', artistRun(a.artist)), open: browse(a.id), play: watchPlaylist(a.playlistId), menu: albumMenu(a),
});
export const playlistCard = (p: Playlist) => card({
  seed: p.id, title: p.title, subtitle: p.id === LIKED_ID ? text(ownerOf(p.id)) : bullets('Playlist', ownerOf(p.id), songs(p)), pinned: p.id === LIKED_ID, open: browse(`VL${p.id}`), menu: playlistMenu(p),
  ...(p.tracks.length && { play: watchPlaylist(p.id) }),
});
export const artistCard = (a: Artist) => card({
  seed: a.id, title: a.name, subtitle: text(`${a.listeners} monthly audience`), open: browse(a.id), circle: true, menu: artistMenu(a),
});

interface RowSpec {
  title: Run; columns?: Text[]; seed?: string; circle?: boolean; index?: number;
  play?: Endpoint; open?: Endpoint; duration?: number; videoId?: string; menu: Node<'menuRenderer'>;
  /** Two lines of text; without it the columns form a table. */
  stacked?: boolean; height?: 'MEDIUM' | 'TALL';
}
const row = (r: RowSpec): Node<'musicResponsiveListItemRenderer'> => ({
  musicResponsiveListItemRenderer: {
    ...(r.seed && { thumbnail: thumb(r.seed, r.circle) }),
    ...(r.play && { overlay: overlay(r.title.text, r.play, 'CENTERED') }),
    ...(r.index !== undefined && { index: text(String(r.index)) }),
    flexColumns: [text(r.title), ...(r.columns ?? [])].map((t, i) => ({
      musicResponsiveListItemFlexColumnRenderer: {
        text: t,
        displayPriority: `MUSIC_RESPONSIVE_LIST_ITEM_COLUMN_DISPLAY_PRIORITY_${i < 2 ? 'HIGH' : 'MEDIUM'}`,
      },
    })),
    ...(r.duration !== undefined && {
      fixedColumns: [{
        musicResponsiveListItemFixedColumnRenderer: {
          text: text(length(r.duration)),
          displayPriority: 'MUSIC_RESPONSIVE_LIST_ITEM_COLUMN_DISPLAY_PRIORITY_HIGH',
          size: 'MUSIC_RESPONSIVE_LIST_ITEM_FIXED_COLUMN_SIZE_SMALL',
        },
      }],
    }),
    ...(r.videoId && { playlistItemData: { videoId: r.videoId } }),
    ...(r.open && { navigationEndpoint: r.open }),
    ...(r.stacked && { flexColumnDisplayStyle: 'MUSIC_RESPONSIVE_LIST_ITEM_FLEX_COLUMN_DISPLAY_STYLE_TWO_LINE_STACK' }),
    itemHeight: `MUSIC_RESPONSIVE_LIST_ITEM_HEIGHT_${r.height ?? 'MEDIUM'}`,
    menu: r.menu,
  },
});

export const songs = (p: Playlist) => `${p.tracks.length} song${p.tracks.length === 1 ? '' : 's'}`;

/** `playlistId` keeps the surrounding list as the queue; without it the server starts a radio. */
export const trackRow = (t: Track, playlistId?: string, stacked = false) => row({
  title: run(t.title, watch(t.videoId, playlistId)), columns: [text(artistRun(t.artist)), text(albumRun(t.album))], stacked,
  seed: t.album.id, play: watch(t.videoId, playlistId), duration: t.seconds, videoId: t.videoId, menu: trackMenu(t, { playlistId }),
});
export const albumTrackRow = (t: Track, index: number) => row({
  title: run(t.title, watch(t.videoId, t.album.playlistId)), columns: [text(artistRun(t.artist)), text(`${t.plays} plays`)], stacked: true,
  index, play: watch(t.videoId, t.album.playlistId), duration: t.seconds, videoId: t.videoId, menu: trackMenu(t),
});
const result = { stacked: true, height: 'TALL' } as const;
export const songResult = (t: Track) => row({ ...result,
  title: run(t.title, watch(t.videoId)), columns: [bullets('Song', artistRun(t.artist), albumRun(t.album), length(t.seconds))],
  seed: t.album.id, play: watch(t.videoId), videoId: t.videoId, menu: trackMenu(t),
});
export const albumResult = (a: Album) => row({ ...result,
  title: run(a.title), columns: [bullets('Album', artistRun(a.artist), String(a.year))], seed: a.id, play: watchPlaylist(a.playlistId), open: browse(a.id), menu: albumMenu(a),
});
export const artistResult = (a: Artist) => row({ ...result,
  title: run(a.name), columns: [bullets('Artist', `${a.listeners} monthly audience`)], seed: a.id, circle: true, open: browse(a.id), menu: artistMenu(a),
});
export const playlistResult = (p: Playlist) => row({ ...result,
  title: run(p.title), columns: [bullets('Playlist', songs(p))], seed: p.id, play: watchPlaylist(p.id), open: browse(`VL${p.id}`), menu: playlistMenu(p),
});

export const queueItem = (t: Track, playlistId: string, index: number, selected: boolean): Node<'playlistPanelVideoRenderer'> => ({
  playlistPanelVideoRenderer: {
    title: text(t.title),
    longBylineText: bullets(artistRun(t.artist), albumRun(t.album), String(t.album.year)),
    shortBylineText: text(t.artist.name),
    thumbnail: thumbnails(t.album.id) satisfies ThumbnailList,
    lengthText: text(length(t.seconds)),
    selected,
    navigationEndpoint: { watchEndpoint: { videoId: t.videoId, playlistId, index } },
    videoId: t.videoId,
    menu: trackMenu(t, { inQueue: true, playlistId }),
  },
});
