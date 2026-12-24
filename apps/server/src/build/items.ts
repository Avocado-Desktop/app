import type { Endpoint, Node, Run, Text, ThumbnailList } from '@sdui/innertube-types';
import type { Album, Artist, Playlist, Track } from '../catalog/seed.ts';
import { browse, bullets, overlay, run, text, thumb, thumbnails, watch, watchPlaylist } from './atoms.ts';

export const length = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
export const artistRun = (a: Artist): Run => run(a.name, browse(a.id));
export const albumRun = (a: Album): Run => run(a.title, browse(a.id));

/** Ids for generated queues, following YouTube's prefixes. */
export const artistShuffleId = (a: Artist) => `RDAO${a.id}`;
export const radioId = (t: Track) => `RDAMVM${t.videoId}`;

interface CardSpec { seed: string; title: string; subtitle: Text; open: Endpoint; play?: Endpoint; circle?: boolean }
const card = ({ seed, title, subtitle, open, play, circle }: CardSpec): Node<'musicTwoRowItemRenderer'> => ({
  musicTwoRowItemRenderer: {
    thumbnailRenderer: thumb(seed, circle),
    aspectRatio: 'MUSIC_TWO_ROW_ITEM_THUMBNAIL_ASPECT_RATIO_SQUARE',
    title: text(run(title, open)),
    subtitle,
    navigationEndpoint: open,
    ...(play && { thumbnailOverlay: overlay(title, play, 'BOTTOM_RIGHT') }),
  },
});
export const albumCard = (a: Album) => card({
  seed: a.id, title: a.title, subtitle: bullets('Album', artistRun(a.artist)), open: browse(a.id), play: watchPlaylist(a.playlistId),
});
export const playlistCard = (p: Playlist) => card({
  seed: p.id, title: p.title, subtitle: bullets('Playlist', `${p.tracks.length} songs`), open: browse(`VL${p.id}`), play: watchPlaylist(p.id),
});
export const artistCard = (a: Artist) => card({
  seed: a.id, title: a.name, subtitle: text(`${a.listeners} monthly audience`), open: browse(a.id), circle: true,
});

interface RowSpec {
  title: Run; columns?: Text[]; seed?: string; circle?: boolean; index?: number;
  play?: Endpoint; open?: Endpoint; duration?: number; videoId?: string;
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
  },
});

/** `playlistId` keeps the surrounding list as the queue; without it the server starts a radio. */
export const trackRow = (t: Track, playlistId?: string) => row({
  title: run(t.title, watch(t.videoId, playlistId)), columns: [text(artistRun(t.artist)), text(albumRun(t.album))],
  seed: t.album.id, play: watch(t.videoId, playlistId), duration: t.seconds, videoId: t.videoId,
});
export const albumTrackRow = (t: Track, index: number) => row({
  title: run(t.title, watch(t.videoId, t.album.playlistId)), columns: [text(artistRun(t.artist)), text(`${t.plays} plays`)],
  index, play: watch(t.videoId, t.album.playlistId), duration: t.seconds, videoId: t.videoId,
});
export const songResult = (t: Track) => row({
  title: run(t.title, watch(t.videoId)), columns: [bullets('Song', artistRun(t.artist), albumRun(t.album), length(t.seconds))],
  seed: t.album.id, play: watch(t.videoId), videoId: t.videoId,
});
export const albumResult = (a: Album) => row({
  title: run(a.title), columns: [bullets('Album', artistRun(a.artist), String(a.year))], seed: a.id, play: watchPlaylist(a.playlistId), open: browse(a.id),
});
export const artistResult = (a: Artist) => row({
  title: run(a.name), columns: [bullets('Artist', `${a.listeners} monthly audience`)], seed: a.id, circle: true, open: browse(a.id),
});
export const playlistResult = (p: Playlist) => row({
  title: run(p.title), columns: [bullets('Playlist', `${p.tracks.length} songs`)], seed: p.id, play: watchPlaylist(p.id), open: browse(`VL${p.id}`),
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
  },
});
