import type { AddToPlaylistResponse, LikeTarget, ShareResponse } from '@sdui/innertube-types';
import { text, thumbnails } from '../build/atoms.ts';
import { songs } from '../build/items.ts';
import { albumByPlaylistId } from '../catalog/seed.ts';
import { getPlaylist, ownPlaylists } from '../library.ts';
import { decodeToken } from '../token.ts';

export function addToPlaylistOptions({ videoId, playlistId }: LikeTarget): AddToPlaylistResponse {
  const wanted = videoId ? [videoId] : (getPlaylist(playlistId ?? '') ?? albumByPlaylistId.get(playlistId ?? ''))?.tracks.map((t) => t.videoId) ?? [];
  return { contents: [{ addToPlaylistRenderer: { playlists: ownPlaylists().map((p) => ({ playlistAddToOptionRenderer: {
    playlistId: p.id, title: text(p.title), shortBylineText: text(songs(p)), thumbnail: thumbnails(p.id),
    containsSelectedVideos: wanted.length && wanted.every((id) => p.tracks.some((t) => t.videoId === id)) ? 'ALL' : 'NONE',
  } })) } }] };
}

export function sharePanel(entity: string, origin: string): ShareResponse | undefined {
  const path = decodeToken<{ path: string }>(entity)?.path;
  if (!path?.startsWith('/') || path.startsWith('//')) return undefined;
  return { actions: [{ openPopupAction: { popup: { unifiedSharePanelRenderer: { contents: [
    { thirdPartyNetworkSection: { copyLinkContainer: { copyLinkRenderer: { shortUrl: origin + path } } } },
  ] } } } }] };
}
