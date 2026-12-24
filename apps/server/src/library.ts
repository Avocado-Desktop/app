import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { LikeStatus, LikeTarget, PlaylistAction } from '@sdui/innertube-types';
import { albumByPlaylistId, artistById, playlistById, trackById, type Playlist, type Track } from './catalog/seed.ts';

/** What the listener did. Everything else in the catalog is fixed. Lists are most recent first. */
interface State {
  liked: string[];
  disliked: string[];
  /** Playlist ids, albums included through their audio playlist id. */
  saved: string[];
  subscribed: string[];
  playlists: { id: string; title: string; description: string; videoIds: string[] }[];
}
const empty = (): State => ({ liked: [], disliked: [], saved: [], subscribed: [], playlists: [] });

/** YouTube Music's own id for the liked songs playlist. */
export const LIKED_ID = 'LM';
const FILE = process.env.VITEST ? undefined : fileURLToPath(new URL('../data/library.json', import.meta.url));

function load(): State {
  if (!FILE || !existsSync(FILE)) return empty();
  try {
    return { ...empty(), ...(JSON.parse(readFileSync(FILE, 'utf8')) as Partial<State>) };
  } catch (error) {
    // Keep the unreadable file for a human instead of overwriting it on the next save
    renameSync(FILE, `${FILE}.broken`);
    console.error('Library file was unreadable and has been set aside:', error);
    return empty();
  }
}
let state = load();
function save() {
  if (!FILE) return;
  mkdirSync(dirname(FILE), { recursive: true });
  writeFileSync(`${FILE}.tmp`, JSON.stringify(state, null, 2));
  renameSync(`${FILE}.tmp`, FILE);
}
const without = (list: string[], id: string) => list.filter((x) => x !== id);
const tracksOf = (ids: string[]) => ids.map((id) => trackById.get(id)).filter((t): t is Track => !!t);

export const resetLibrary = () => { state = empty(); };

export const likeStatus = (videoId: string): LikeStatus =>
  state.liked.includes(videoId) ? 'LIKE' : state.disliked.includes(videoId) ? 'DISLIKE' : 'INDIFFERENT';
export const isSaved = (playlistId: string) => state.saved.includes(playlistId);
export const isSubscribed = (artistId: string) => state.subscribed.includes(artistId);
export const isOwn = (playlistId: string) => state.playlists.some((p) => p.id === playlistId);

/** Returns false when the target doesn't exist. Liking a playlist or album is how it gets saved. */
export function rate({ videoId, playlistId }: LikeTarget, status: LikeStatus): boolean {
  if (videoId) {
    if (!trackById.has(videoId)) return false;
    state.liked = without(state.liked, videoId);
    state.disliked = without(state.disliked, videoId);
    if (status === 'LIKE') state.liked.unshift(videoId);
    if (status === 'DISLIKE') state.disliked.unshift(videoId);
  } else if (playlistId && (playlistById.has(playlistId) || albumByPlaylistId.has(playlistId))) {
    state.saved = without(state.saved, playlistId);
    if (status === 'LIKE') state.saved.unshift(playlistId);
  } else return false;
  save();
  return true;
}
export function subscribe(ids: string[], on: boolean): boolean {
  if (!ids.length || !ids.every((id) => artistById.has(id))) return false;
  state.subscribed = state.subscribed.filter((id) => !ids.includes(id));
  if (on) state.subscribed.unshift(...ids);
  save();
  return true;
}

export function createPlaylist(title: string, description = '', videoIds: string[] = []): string | undefined {
  if (!title.trim()) return undefined;
  const id = `PLown${Date.now().toString(36)}${Math.floor(Math.random() * 1e6).toString(36)}`;
  state.playlists.unshift({ id, title: title.trim(), description: description.trim(), videoIds: tracksOf(videoIds).map((t) => t.videoId) });
  save();
  return id;
}
export function deletePlaylist(id: string): boolean {
  if (!isOwn(id)) return false;
  state.playlists = state.playlists.filter((p) => p.id !== id);
  save();
  return true;
}
export function editPlaylist(id: string, actions: PlaylistAction[]): boolean {
  const target = state.playlists.find((p) => p.id === id);
  if (!target) return false;
  for (const a of actions) {
    switch (a.action) {
      case 'ACTION_ADD_VIDEO':
        if (trackById.has(a.addedVideoId) && !target.videoIds.includes(a.addedVideoId)) target.videoIds.push(a.addedVideoId);
        break;
      case 'ACTION_REMOVE_VIDEO': target.videoIds = without(target.videoIds, a.removedVideoId); break;
      case 'ACTION_SET_PLAYLIST_NAME': if (a.playlistName.trim()) target.title = a.playlistName.trim(); break;
      case 'ACTION_SET_PLAYLIST_DESCRIPTION': target.description = a.playlistDescription.trim(); break;
    }
  }
  save();
  return true;
}

const own = (p: State['playlists'][number]): Playlist => ({ ...p, moods: [], tracks: tracksOf(p.videoIds) });
export const ownPlaylists = (): Playlist[] => state.playlists.map(own);
export const likedSongs = (): Playlist => ({
  id: LIKED_ID, title: 'Liked Music', description: 'Songs you like end up here.', moods: [], tracks: tracksOf(state.liked),
});
/** Any playlist by id: the catalog's, the listener's, or liked songs. */
export function getPlaylist(id: string): Playlist | undefined {
  if (id === LIKED_ID) return likedSongs();
  const mine = state.playlists.find((p) => p.id === id);
  return mine ? own(mine) : playlistById.get(id);
}
/** Who a playlist is credited to. */
export const ownerOf = (id: string) => (id === LIKED_ID ? 'Auto playlist' : isOwn(id) ? 'You' : 'Avocado');
export const savedIds = (): readonly string[] => state.saved;
export const subscriptions = () => state.subscribed.map((id) => artistById.get(id)!).filter(Boolean);
