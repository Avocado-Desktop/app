import type { GuideResponse, Node } from '@sdui/innertube-types';
import { PINNED, browse, button, playButton, text, watchPlaylist } from '../build/atoms.ts';
import { playlistById, type Playlist } from '../catalog/seed.ts';
import { likedSongs, ownPlaylists, ownerOf, savedIds } from '../library.ts';

const entry = (title: string, iconType: string, browseId: string): Node<'guideEntryRenderer'> => ({
  guideEntryRenderer: { navigationEndpoint: browse(browseId), icon: { iconType }, formattedTitle: text(title), isPrimary: true },
});
const playlist = (p: Playlist, pinned = false): Node<'guideEntryRenderer'> => ({
  guideEntryRenderer: {
    navigationEndpoint: browse(`VL${p.id}`), formattedTitle: text(p.title), formattedSubtitle: text(ownerOf(p.id)),
    ...(pinned && { subtitleBadges: [PINNED] }),
    ...(p.tracks.length && { mouseOverButton: playButton(p.title, watchPlaylist(p.id)) }),
  },
});

export const guide = (): GuideResponse => ({
  items: [
    { guideSectionRenderer: { items: [entry('Home', 'TAB_HOME', 'FEmusic_home'), entry('Explore', 'TAB_EXPLORE', 'FEmusic_explore'), entry('Library', 'TAB_BOOKMARK', 'FEmusic_library_landing')] } },
    { guideSectionRenderer: {
      header: { guideSectionButtonListHeaderRenderer: { buttons: [button('New playlist', { createPlaylistEndpoint: {} }, 'ADD', 'STYLE_SECONDARY')] } },
      items: [playlist(likedSongs(), true), ...[...ownPlaylists(), ...savedIds().flatMap((id) => playlistById.get(id) ?? [])].map((p) => playlist(p))],
    } },
  ],
});
