import type { BrowseResponse, RendererNode } from '@sdui/innertube-types';
import { browse, text } from '../build/atoms.ts';
import { chips, message, singleColumn } from '../build/containers.ts';
import { albumCard, artistCard, playlistCard, trackRow } from '../build/items.ts';
import { albumByPlaylistId, playlistById } from '../catalog/seed.ts';
import { LIKED_ID, likedSongs, ownPlaylists, savedIds, subscriptions } from '../library.ts';

const albums = () => savedIds().flatMap((id) => albumByPlaylistId.get(id) ?? []);
const playlists = () => [likedSongs(), ...ownPlaylists(), ...savedIds().flatMap((id) => playlistById.get(id) ?? [])];

/** The ids YouTube Music uses for each library filter. */
const FILTERS: [title: string, browseId: string, contents: () => RendererNode[]][] = [
  ['Playlists', 'FEmusic_liked_playlists', () => playlists().map(playlistCard)],
  ['Songs', 'FEmusic_liked_videos', () => likedSongs().tracks.map((t) => trackRow(t, LIKED_ID))],
  ['Albums', 'FEmusic_liked_albums', () => albums().map(albumCard)],
  ['Artists', 'FEmusic_library_corpus_track_artists', () => subscriptions().map(artistCard)],
];
export const LANDING = 'FEmusic_library_landing';

export function library(browseId: string): BrowseResponse | undefined {
  const filter = FILTERS.find(([, id]) => id === browseId);
  if (!filter && browseId !== LANDING) return undefined;
  const items = filter ? filter[2]() : [...playlists().map(playlistCard), ...albums().map(albumCard), ...subscriptions().map(artistCard)];
  const header = chips(FILTERS.map(([title, id]) => ({ title, selected: id === browseId, select: browse(id), deselect: browse(LANDING) })));
  const body: RendererNode = !items.length
    ? message(text(`No ${filter![0].toLowerCase()} yet. What you like, save or subscribe to shows up here.`))
    : filter?.[0] === 'Songs' ? { musicShelfRenderer: { contents: items } } : { gridRenderer: { items, itemSize: 'COLLECTION_STYLE_ITEM_SIZE_SMALL' } };
  return singleColumn([body], { header: { musicSideAlignedItemRenderer: { startItems: [header] } } });
}
