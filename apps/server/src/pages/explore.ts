import type { BrowseResponse, Node } from '@sdui/innertube-types';
import { browse, text } from '../build/atoms.ts';
import { carousel, grid, moodButton, shelf, singleColumn } from '../build/containers.ts';
import { albumCard, artistCard, playlistCard, trackRow } from '../build/items.ts';
import { MOODS, albums, artists, playlists, tracks, type Mood } from '../catalog/seed.ts';
import { decodeToken } from '../token.ts';

const moods = Object.keys(MOODS) as Mood[];
const newest = [...albums].sort((a, b) => b.year - a.year);
const charting = [...tracks].sort((a, b) => parseInt(b.plays) - parseInt(a.plays));

const nav = (title: string, iconType: string, browseId: string): Node<'musicNavigationButtonRenderer'> => ({
  musicNavigationButtonRenderer: { buttonText: text(title), iconStyle: { icon: { iconType } }, clickCommand: browse(browseId) },
});

export const explore = (): BrowseResponse => singleColumn([
  {
    gridRenderer: {
      items: [
        nav('New releases', 'MUSIC_NEW_RELEASE', 'FEmusic_new_releases'),
        nav('Charts', 'TRENDING_UP', 'FEmusic_charts'),
        nav('Moods & genres', 'STICKER_EMOTICON', 'FEmusic_moods_and_genres'),
      ],
    },
  },
  carousel('New albums', newest.slice(0, 8).map(albumCard), { more: browse('FEmusic_new_releases') }),
  carousel('Moods & genres', moods.map(moodButton), { more: browse('FEmusic_moods_and_genres'), perColumn: 2 }),
  carousel('Trending', charting.slice(0, 12).map((t) => trackRow(t, undefined, true)), { more: browse('FEmusic_charts'), perColumn: 4 }),
]);

export const newReleases = (): BrowseResponse => singleColumn([grid('New releases', newest.map(albumCard))]);
export const charts = (): BrowseResponse => singleColumn([
  shelf('Top songs', charting.slice(0, 20).map((t) => trackRow(t))),
  carousel('Top artists', [...artists].sort((a, b) => listeners(b.listeners) - listeners(a.listeners)).map(artistCard)),
]);
const listeners = (s: string) => parseFloat(s) * (s.endsWith('M') ? 1000 : 1);

export const moodIndex = (): BrowseResponse => singleColumn([grid('Moods & genres', moods.map(moodButton))]);
export function moodCategory(params?: string): BrowseResponse | undefined {
  const mood = decodeToken<{ mood: Mood }>(params)?.mood;
  if (!mood || !(mood in MOODS)) return undefined;
  return {
    ...singleColumn([
      carousel(`${MOODS[mood].title} playlists`, playlists.filter((p) => p.moods.includes(mood)).map(playlistCard)),
      carousel('Albums', albums.filter((a) => a.artist.moods.includes(mood)).map(albumCard)),
      carousel('Artists', artists.filter((a) => a.moods.includes(mood)).map(artistCard)),
    ]),
  };
}
