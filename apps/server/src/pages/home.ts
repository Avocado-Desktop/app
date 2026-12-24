import type { BrowseResponse, RendererNode } from '@sdui/innertube-types';
import { browse, thumb } from '../build/atoms.ts';
import { carousel, chips, continuations, moodButton, singleColumn } from '../build/containers.ts';
import { albumCard, artistCard, playlistCard, radioId, trackRow } from '../build/items.ts';
import { MOODS, albums, artists, hash, playlists, tracks, type Mood } from '../catalog/seed.ts';
import { decodeToken, encodeToken } from '../token.ts';

const PAGE_SIZE = 3;
export interface HomeToken { page: 'home'; offset: number; mood?: Mood }

/** The home page, top to bottom. Reorder, add or remove shelves here; the frontend needs no change. */
function shelves(mood?: Mood): RendererNode[] {
  const fits = (moods: Mood[]) => !mood || moods.includes(mood);
  const myArtists = artists.filter((a) => fits(a.moods));
  const myAlbums = albums.filter((a) => fits(a.artist.moods));
  const quick = tracks.filter((t) => fits(t.artist.moods)).sort((a, b) => hash(a.videoId) - hash(b.videoId)).slice(0, 16);

  return [
    carousel('Quick picks', quick.map((t) => trackRow(t, radioId(t), true)), { strapline: 'Start a radio from a song', perColumn: 4 }),
    carousel(mood ? `${MOODS[mood].title} playlists` : 'Made for right now', playlists.filter((p) => fits(p.moods)).map(playlistCard)),
    carousel('New releases', myAlbums.filter((a) => a.year >= 2024).map(albumCard), { more: browse('FEmusic_new_releases') }),
    carousel('Artists you might like', myArtists.map(artistCard)),
    carousel('From the back catalogue', myAlbums.filter((a) => a.year < 2024).map(albumCard), { strapline: 'Still good' }),
    ...(mood ? [] : [carousel('Moods', (Object.keys(MOODS) as Mood[]).map(moodButton), { more: browse('FEmusic_moods_and_genres'), perColumn: 2 })]),
    ...myArtists.slice(0, 2).map((a) => carousel(a.name, albums.filter((x) => x.artist === a).map(albumCard), { strapline: 'More from', more: browse(a.id) })),
  ];
}

const isMood = (m: unknown): m is Mood => typeof m === 'string' && m in MOODS;
const nextToken = (offset: number, total: number, mood?: Mood): HomeToken | undefined =>
  offset < total ? { page: 'home', offset, ...(mood && { mood }) } : undefined;

export function home(params?: string): BrowseResponse {
  const requested = decodeToken<{ mood: Mood }>(params)?.mood;
  const mood = isMood(requested) ? requested : undefined;
  const all = shelves(mood);
  const header = chips((Object.keys(MOODS) as Mood[]).map((m) => ({
    title: MOODS[m].title,
    selected: m === mood,
    select: browse('FEmusic_home', encodeToken({ mood: m })),
    deselect: browse('FEmusic_home'),
  })));
  return {
    ...singleColumn(all.slice(0, PAGE_SIZE), { header, next: nextToken(PAGE_SIZE, all.length, mood) }),
    background: thumb(`home-${mood ?? 'all'}`),
  };
}

export function homeContinuation({ offset, mood }: Partial<HomeToken>): BrowseResponse {
  const all = shelves(isMood(mood) ? mood : undefined);
  const start = Math.max(0, Number(offset) || 0);
  const next = nextToken(start + PAGE_SIZE, all.length, isMood(mood) ? mood : undefined);
  return {
    continuationContents: {
      sectionListContinuation: { contents: all.slice(start, start + PAGE_SIZE), ...(next && { continuations: continuations(next) }) },
    },
  };
}
