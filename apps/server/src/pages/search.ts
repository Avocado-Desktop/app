import type { RendererNode, SearchResponse, SuggestionsResponse } from '@sdui/innertube-types';
import { SHUFFLE, browse, bullets, button, run, text, thumb, watch, watchPlaylist } from '../build/atoms.ts';
import { chips, message, sectionList, shelf, tab } from '../build/containers.ts';
import { albumResult, artistResult, artistRun, artistShuffleId, playlistResult, songResult } from '../build/items.ts';
import { albums, artists, playlists, tracks } from '../catalog/seed.ts';
import { ownPlaylists } from '../library.ts';
import { decodeToken, encodeToken } from '../token.ts';

const fold = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().trim();

const KINDS = ['Songs', 'Albums', 'Artists', 'Playlists'] as const;
type Kind = (typeof KINDS)[number];

function find(query: string) {
  const words = fold(query).split(/\s+/).filter(Boolean);
  const hit = (...fields: string[]) => {
    const haystack = fold(fields.join(' '));
    return words.length > 0 && words.every((w) => haystack.includes(w));
  };
  return {
    artists: artists.filter((a) => hit(a.name)),
    albums: albums.filter((a) => hit(a.title, a.artist.name)),
    tracks: tracks.filter((t) => hit(t.title, t.artist.name)),
    playlists: [...ownPlaylists(), ...playlists].filter((p) => hit(p.title, p.description)),
  };
}
type Results = ReturnType<typeof find>;

/** The big "Top result" card: an artist if the name matches, otherwise the first song. */
function topResult({ artists: [a], tracks: songs }: Results): RendererNode | undefined {
  const [song] = songs;
  if (a) {
    return { musicCardShelfRenderer: {
      thumbnail: thumb(a.id, true), title: text(run(a.name, browse(a.id))), subtitle: bullets('Artist', `${a.listeners} monthly audience`), onTap: browse(a.id),
      contents: songs.filter((t) => t.artist === a).slice(0, 3).map(songResult),
      buttons: [button('Shuffle', watchPlaylist(artistShuffleId(a), SHUFFLE), 'MUSIC_SHUFFLE', 'STYLE_DARK_ON_WHITE'), button('Mix', watchPlaylist(`RDEM${a.id}`), 'MIX', 'STYLE_BLUE_TEXT')],
    } };
  }
  if (song) {
    return { musicCardShelfRenderer: {
      thumbnail: thumb(song.album.id), title: text(run(song.title, watch(song.videoId))), subtitle: bullets('Song', artistRun(song.artist)), onTap: watch(song.videoId),
      buttons: [button('Play', watch(song.videoId), 'PLAY_ARROW', 'STYLE_DARK_ON_WHITE')],
    } };
  }
  return undefined;
}

export function search(query: string, params?: string): SearchResponse {
  const kind = decodeToken<{ kind: Kind }>(params)?.kind;
  const results = find(query);
  const rows: Record<Kind, RendererNode[]> = {
    Songs: results.tracks.map(songResult), Albums: results.albums.map(albumResult),
    Artists: results.artists.map(artistResult), Playlists: results.playlists.map(playlistResult),
  };
  const link = (k?: Kind) => ({ searchEndpoint: { query, ...(k && { params: encodeToken({ kind: k }) }) } });
  const top = kind ? undefined : topResult(results);
  const contents: RendererNode[] = [
    ...(top ? [top] : []),
    ...KINDS.filter((k) => (!kind || k === kind) && rows[k].length).map((k) =>
      kind || rows[k].length <= 4 ? shelf(k, rows[k]) : shelf(k, rows[k].slice(0, 4), { text: 'Show all', endpoint: link(k) })),
  ];
  if (!contents.length) contents.push(message(text(`No results for “${query}”. Try an artist such as Gantry or Mira Okonedo.`)));
  const header = chips(KINDS.map((k) => ({ title: k, selected: k === kind, select: link(k), deselect: link() })));
  return { contents: { tabbedSearchResultsRenderer: { tabs: [tab(sectionList(contents, { header }))] } } };
}

export function suggestions(input: string): SuggestionsResponse {
  const needle = fold(input);
  if (!needle) return {};
  const results = find(input);
  const titles = [...new Set([...results.artists.map((a) => a.name), ...results.albums.map((a) => a.title), ...results.tracks.map((t) => t.title)])].slice(0, 5);
  const highlight = (title: string) => {
    const at = title.toLowerCase().indexOf(input.trim().toLowerCase());
    if (at < 0) return text(title);
    const end = at + input.trim().length;
    return text(...[{ text: title.slice(0, at) }, { text: title.slice(at, end), bold: true }, { text: title.slice(end) }].filter((r) => r.text));
  };
  const direct = [...results.artists.slice(0, 2).map(artistResult), ...results.tracks.slice(0, 2).map(songResult)];
  return {
    contents: [
      ...(titles.length ? [{ searchSuggestionsSectionRenderer: { contents: titles.map((query) => ({
        searchSuggestionRenderer: { suggestion: highlight(query), navigationEndpoint: { searchEndpoint: { query } }, icon: { iconType: 'SEARCH' } },
      })) } }] : []),
      ...(direct.length ? [{ searchSuggestionsSectionRenderer: { contents: direct } }] : []),
    ],
  };
}
