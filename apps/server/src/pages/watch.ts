/** The two lazy tabs of the player page. Their browse ids come from the `next` response. */
import type { BrowseResponse } from '@sdui/innertube-types';
import { browse, text } from '../build/atoms.ts';
import { carousel, sectionList } from '../build/containers.ts';
import { albumCard, artistCard, playlistCard, radioId, trackRow } from '../build/items.ts';
import { LYRICS } from '../catalog/lyrics.ts';
import { albums, artists, playlists, trackById, type Track } from '../catalog/seed.ts';
import { related as relatedTracks } from './next.ts';

export const lyricsId = (t: Track) => (LYRICS[t.title] ? `MPLYt_${t.videoId}` : undefined);
export const relatedId = (t: Track) => `MPTRt_${t.videoId}`;

export function lyrics(videoId: string): BrowseResponse | undefined {
  const track = trackById.get(videoId);
  const words = track && LYRICS[track.title];
  if (!words) return undefined;
  return { contents: sectionList([{ musicDescriptionShelfRenderer: {
    description: text(words), maxCollapsedLines: 0, footer: text(`Source: ${track.artist.name}`),
  } }]) };
}

export function relatedPage(videoId: string): BrowseResponse | undefined {
  const track = trackById.get(videoId);
  if (!track) return undefined;
  const { artist } = track;
  const shares = (moods: readonly string[]) => moods.some((m) => (artist.moods as string[]).includes(m));
  return { contents: sectionList([
    carousel('You might also like', relatedTracks(track).slice(0, 12).map((t) => trackRow(t, radioId(t), true)), { perColumn: 4 }),
    carousel('Recommended playlists', playlists.filter((p) => shares(p.moods)).map(playlistCard)),
    carousel('Similar artists', artists.filter((a) => a !== artist && shares(a.moods)).map(artistCard)),
    carousel(artist.name, albums.filter((a) => a.artist === artist).map(albumCard), { strapline: 'More from', more: browse(artist.id) }),
    { musicDescriptionShelfRenderer: { header: text('About the artist'), description: text(artist.bio) } },
  ]) };
}
