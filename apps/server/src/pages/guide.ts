import type { GuideResponse, Node } from '@sdui/innertube-types';
import { browse, text } from '../build/atoms.ts';
import { likedSongs, ownPlaylists } from '../library.ts';

const entry = (title: string, iconType: string, browseId: string, isPrimary = false): Node<'guideEntryRenderer'> => ({
  guideEntryRenderer: { navigationEndpoint: browse(browseId), icon: { iconType }, formattedTitle: text(title), isPrimary },
});

const newPlaylist: Node<'guideEntryRenderer'> = {
  guideEntryRenderer: { navigationEndpoint: { createPlaylistEndpoint: {} }, icon: { iconType: 'ADD' }, formattedTitle: text('New playlist') },
};

export const guide = (): GuideResponse => ({
  items: [
    { guideSectionRenderer: { items: [entry('Home', 'TAB_HOME', 'FEmusic_home', true), entry('Explore', 'TAB_EXPLORE', 'FEmusic_explore', true), entry('Library', 'TAB_BOOKMARK', 'FEmusic_library_landing', true)] } },
    { guideSectionRenderer: { items: [newPlaylist, ...[likedSongs(), ...ownPlaylists()].map((p) => entry(p.title, '', `VL${p.id}`))] } },
  ],
});
