import type { Endpoint, LikeStatus, Node, RendererNode } from '@sdui/innertube-types';
import type { Album, Artist, Playlist, Track } from '../catalog/seed.ts';
import { LIKED_ID, isOwn, isSaved, likeStatus } from '../library.ts';
import { encodeToken } from '../token.ts';
import { SHUFFLE, browse, label, text, watchPlaylist } from './atoms.ts';

const nav = (title: string, iconType: string, navigationEndpoint: Endpoint): RendererNode => ({
  menuNavigationItemRenderer: { text: text(title), icon: { iconType }, navigationEndpoint },
});
const service = (title: string, iconType: string, serviceEndpoint: Endpoint): RendererNode => ({
  menuServiceItemRenderer: { text: text(title), icon: { iconType }, serviceEndpoint },
});
const share = (path: string) => nav('Share', 'SHARE', { shareEntityEndpoint: { serializedShareEntity: encodeToken({ path }) } });
const enqueue = (queueTarget: { videoId?: string; playlistId?: string }): RendererNode[] => [
  service('Play next', 'QUEUE_PLAY_NEXT', { queueAddEndpoint: { queueTarget, queueInsertPosition: 'INSERT_AFTER_CURRENT_VIDEO' } }),
  service('Add to queue', 'ADD_TO_REMOTE_QUEUE', { queueAddEndpoint: { queueTarget, queueInsertPosition: 'INSERT_AT_END' } }),
];
const like = (target: { videoId?: string; playlistId?: string }, status: LikeStatus): Endpoint => ({ likeEndpoint: { status, target } });
const menu = (items: RendererNode[], topLevelButtons?: RendererNode[]): Node<'menuRenderer'> => ({
  menuRenderer: { items, ...(topLevelButtons && { topLevelButtons }), accessibility: label('Action menu') },
});

export const likeButton = (videoId: string): Node<'likeButtonRenderer'> => ({
  likeButtonRenderer: {
    target: { videoId }, likeStatus: likeStatus(videoId),
    serviceEndpoints: (['LIKE', 'DISLIKE', 'INDIFFERENT'] as const).map((s) => like({ videoId }, s)),
  },
});

/** `inQueue` adds removal from the queue, `playlistId` removal from that playlist when it's the listener's own. */
export function trackMenu(t: Track, { inQueue = false, playlistId = '' } = {}): Node<'menuRenderer'> {
  const target = { videoId: t.videoId };
  return menu([
    nav('Start mix', 'MIX', { watchEndpoint: { videoId: t.videoId, playlistId: `RDAMVM${t.videoId}` } }),
    ...enqueue(target),
    { toggleMenuServiceItemRenderer: {
      defaultText: text('Add to liked songs'), defaultIcon: { iconType: 'FAVORITE' }, defaultServiceEndpoint: like(target, 'LIKE'),
      toggledText: text('Remove from liked songs'), toggledIcon: { iconType: 'UNFAVORITE' }, toggledServiceEndpoint: like(target, 'INDIFFERENT'),
      isToggled: likeStatus(t.videoId) === 'LIKE',
    } },
    nav('Save to playlist', 'ADD_TO_PLAYLIST', { addToPlaylistEndpoint: target }),
    ...(isOwn(playlistId) ? [service('Remove from playlist', 'REMOVE_FROM_PLAYLIST', {
      playlistEditEndpoint: { playlistId, actions: [{ action: 'ACTION_REMOVE_VIDEO', removedVideoId: t.videoId }] },
    })] : []),
    ...(inQueue ? [service('Remove from queue', 'REMOVE', { removeFromQueueEndpoint: target })] : []),
    nav('Go to album', 'ALBUM', browse(t.album.id)),
    nav('Go to artist', 'ARTIST', browse(t.artist.id)),
    share(`/watch?v=${t.videoId}`),
  ], [likeButton(t.videoId)]);
}

const saveItem = (playlistId: string): RendererNode => ({ toggleMenuServiceItemRenderer: {
  defaultText: text('Save to library'), defaultIcon: { iconType: 'BOOKMARK_BORDER' }, defaultServiceEndpoint: like({ playlistId }, 'LIKE'),
  toggledText: text('Remove from library'), toggledIcon: { iconType: 'BOOKMARK' }, toggledServiceEndpoint: like({ playlistId }, 'INDIFFERENT'),
  isToggled: isSaved(playlistId),
} });

export function playlistMenu(p: Playlist): Node<'menuRenderer'> {
  const own = isOwn(p.id);
  return menu([
    ...(p.tracks.length ? [
      nav('Shuffle play', 'MUSIC_SHUFFLE', watchPlaylist(p.id, SHUFFLE)),
      nav('Start mix', 'MIX', watchPlaylist(`RDAMPL${p.id}`)),
      ...enqueue({ playlistId: p.id }),
    ] : []),
    ...(own ? [
      nav('Edit playlist', 'EDIT', { playlistEditorEndpoint: { playlistId: p.id } }),
      nav('Delete playlist', 'DELETE', { deletePlaylistEndpoint: { playlistId: p.id } }),
    ] : p.id === LIKED_ID ? [] : [saveItem(p.id)]),
    share(`/playlist?list=${p.id}`),
  ]);
}
export const albumMenu = (a: Album) => menu([
  nav('Shuffle play', 'MUSIC_SHUFFLE', watchPlaylist(a.playlistId, SHUFFLE)),
  nav('Start mix', 'MIX', watchPlaylist(`RDAMPL${a.playlistId}`)),
  ...enqueue({ playlistId: a.playlistId }),
  saveItem(a.playlistId),
  nav('Save to playlist', 'ADD_TO_PLAYLIST', { addToPlaylistEndpoint: { playlistId: a.playlistId } }),
  nav('Go to artist', 'ARTIST', browse(a.artist.id)),
  share(`/browse/${a.id}`),
]);
export const artistMenu = (a: Artist) => menu([
  nav('Shuffle play', 'MUSIC_SHUFFLE', watchPlaylist(`RDAO${a.id}`, SHUFFLE)),
  nav('Start mix', 'MIX', watchPlaylist(`RDEM${a.id}`)),
  share(`/browse/${a.id}`),
]);
export const saveToggle = (playlistId: string): Node<'toggleButtonRenderer'> => ({ toggleButtonRenderer: {
  isToggled: isSaved(playlistId), defaultIcon: { iconType: 'BOOKMARK_BORDER' }, toggledIcon: { iconType: 'BOOKMARK' },
  defaultServiceEndpoint: like({ playlistId }, 'LIKE'), toggledServiceEndpoint: like({ playlistId }, 'INDIFFERENT'),
} });
