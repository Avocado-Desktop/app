import type { BrowseResponse, Node, RendererMap } from '@sdui/innertube-types';
import { SHUFFLE, browse, bullets, button, playButton, text, thumb, watchPlaylist } from '../build/atoms.ts';
import { carousel, sectionList, shelf, tab } from '../build/containers.ts';
import { albumCard, albumTrackRow, artistCard, artistRun, artistShuffleId, trackRow } from '../build/items.ts';
import { albumById, albums, artistById, artists, playlistById, type Track } from '../catalog/seed.ts';

const total = (list: Track[]) => `${Math.round(list.reduce((sum, t) => sum + t.seconds, 0) / 60)} minutes`;
const count = (list: Track[]) => `${list.length} song${list.length === 1 ? '' : 's'}`;

const twoColumn = (header: RendererMap['musicResponsiveHeaderRenderer'], secondary: Node<'sectionListRenderer'>, seed: string): BrowseResponse => ({
  contents: {
    twoColumnBrowseResultsRenderer: {
      tabs: [tab(sectionList([{ musicResponsiveHeaderRenderer: header }]))],
      secondaryContents: secondary,
    },
  },
  background: thumb(seed),
});
const actions = (name: string, playlistId: string) => [
  playButton(name, watchPlaylist(playlistId)),
  button('Shuffle', watchPlaylist(playlistId, SHUFFLE), 'MUSIC_SHUFFLE'),
];
const description = (value: string): Node<'musicDescriptionShelfRenderer'> => ({ musicDescriptionShelfRenderer: { description: text(value) } });

export function playlist(id: string): BrowseResponse | undefined {
  const p = playlistById.get(id);
  if (!p) return undefined;
  return twoColumn({
    thumbnail: thumb(p.id), title: text(p.title), subtitle: text('Playlist'), secondSubtitle: bullets(count(p.tracks), total(p.tracks)),
    description: description(p.description), buttons: actions(p.title, p.id),
  }, sectionList([{
    musicPlaylistShelfRenderer: { playlistId: p.id, contents: p.tracks.map((t) => trackRow(t, p.id)), collapsedItemCount: p.tracks.length },
  }]), p.id);
}

export function album(id: string): BrowseResponse | undefined {
  const a = albumById.get(id);
  if (!a) return undefined;
  const others = albums.filter((x) => x.artist === a.artist && x !== a);
  return twoColumn({
    thumbnail: thumb(a.id), title: text(a.title), subtitle: bullets('Album', String(a.year)), straplineTextOne: text(artistRun(a.artist)),
    secondSubtitle: bullets(count(a.tracks), total(a.tracks)), buttons: actions(a.title, a.playlistId),
  }, sectionList([
    { musicShelfRenderer: { contents: a.tracks.map((t, i) => albumTrackRow(t, i + 1)) } },
    ...(others.length ? [carousel(`More from ${a.artist.name}`, others.map(albumCard), { more: browse(a.artist.id) })] : []),
  ]), a.id);
}

export function artist(id: string): BrowseResponse | undefined {
  const a = artistById.get(id);
  if (!a) return undefined;
  const own = albums.filter((x) => x.artist === a);
  const top = own.flatMap((x) => x.tracks).sort((x, y) => parseInt(y.plays) - parseInt(x.plays)).slice(0, 5);
  const similar = artists.filter((x) => x !== a && x.moods.some((m) => a.moods.includes(m)));
  return {
    header: {
      musicImmersiveHeaderRenderer: {
        title: text(a.name), description: text(a.bio), thumbnail: thumb(a.id), monthlyListenerCount: text(`${a.listeners} monthly audience`),
        playButton: button('Shuffle', watchPlaylist(artistShuffleId(a), SHUFFLE), 'MUSIC_SHUFFLE', 'STYLE_DARK_ON_WHITE'),
        startRadioButton: button('Mix', watchPlaylist(`RDEM${a.id}`), 'MIX'),
      },
    },
    contents: {
      singleColumnBrowseResultsRenderer: {
        tabs: [tab(sectionList([
          shelf('Top songs', top.map((t) => trackRow(t, artistShuffleId(a)))),
          carousel('Albums', own.map(albumCard)),
          carousel('Fans might also like', similar.map(artistCard)),
          { musicDescriptionShelfRenderer: { header: text('About'), subheader: text(`${a.listeners} monthly audience`), description: text(a.bio) } },
        ]))],
      },
    },
  };
}
