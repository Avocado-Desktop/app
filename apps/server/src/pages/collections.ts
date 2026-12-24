import type { BrowseResponse, Node, RendererMap } from '@sdui/innertube-types';
import { SHUFFLE, browse, bullets, button, playButton, text, thumb, watchPlaylist } from '../build/atoms.ts';
import { carousel, message, sectionList, shelf, tab } from '../build/containers.ts';
import { albumCard, albumTrackRow, artistCard, artistRun, artistShuffleId, trackRow } from '../build/items.ts';
import { artistMenu, albumMenu, playlistMenu, saveToggle } from '../build/menus.ts';
import { albumById, albums, artistById, artists, type Track } from '../catalog/seed.ts';
import { LIKED_ID, getPlaylist, isOwn, isSubscribed } from '../library.ts';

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
const description = (value: string): Node<'musicDescriptionShelfRenderer'> => ({ musicDescriptionShelfRenderer: { description: text(value) } });

export function playlist(id: string): BrowseResponse | undefined {
  const p = getPlaylist(id);
  if (!p) return undefined;
  const lead = isOwn(p.id) ? [button('Edit', { playlistEditorEndpoint: { playlistId: p.id } }, 'EDIT', 'STYLE_MONO_ICON')] : p.id === LIKED_ID ? [] : [saveToggle(p.id)];
  const play = p.tracks.length ? [playButton(p.title, watchPlaylist(p.id))] : [];
  return twoColumn({
    thumbnail: thumb(p.id), title: text(p.title), subtitle: text('Playlist'), secondSubtitle: bullets(count(p.tracks), total(p.tracks)),
    ...(p.description && { description: description(p.description) }), buttons: [...lead, ...play, playlistMenu(p)],
  }, sectionList([p.tracks.length ? {
    musicPlaylistShelfRenderer: { playlistId: p.id, contents: p.tracks.map((t) => trackRow(t, p.id, true)), collapsedItemCount: p.tracks.length },
  } : message(text(p.id === LIKED_ID ? 'No liked songs yet. Tap the thumbs up on a song to add it here.' : 'This playlist is empty. Use “Save to playlist” in any song’s menu to fill it.'))]), p.id);
}

export function album(id: string): BrowseResponse | undefined {
  const a = albumById.get(id);
  if (!a) return undefined;
  const others = albums.filter((x) => x.artist === a.artist && x !== a);
  return twoColumn({
    thumbnail: thumb(a.id), title: text(a.title), subtitle: bullets('Album', String(a.year)), straplineTextOne: text(artistRun(a.artist)),
    secondSubtitle: bullets(count(a.tracks), total(a.tracks)), buttons: [saveToggle(a.playlistId), playButton(a.title, watchPlaylist(a.playlistId)), albumMenu(a)],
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
        startRadioButton: button('Mix', watchPlaylist(`RDEM${a.id}`), 'MIX', 'STYLE_DARK_ON_WHITE'),
        subscriptionButton: { subscribeButtonRenderer: {
          channelId: a.id, subscribed: isSubscribed(a.id), subscriberCountText: text(a.listeners),
          subscribedButtonText: text('Subscribed'), unsubscribedButtonText: text('Subscribe'),
          serviceEndpoints: [{ subscribeEndpoint: { channelIds: [a.id] } }, { unsubscribeEndpoint: { channelIds: [a.id] } }],
        } },
        menu: artistMenu(a),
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
