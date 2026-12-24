import type { GuideResponse, Node } from '@sdui/innertube-types';
import { browse, text } from '../build/atoms.ts';
import { playlists } from '../catalog/seed.ts';

const entry = (title: string, iconType: string, browseId: string, isPrimary = false): Node<'guideEntryRenderer'> => ({
  guideEntryRenderer: { navigationEndpoint: browse(browseId), icon: { iconType }, formattedTitle: text(title), isPrimary },
});

export const guide = (): GuideResponse => ({
  items: [
    { guideSectionRenderer: { items: [entry('Home', 'TAB_HOME', 'FEmusic_home', true), entry('Explore', 'TAB_EXPLORE', 'FEmusic_explore', true)] } },
    { guideSectionRenderer: { items: playlists.slice(0, 5).map((p) => entry(p.title, 'PLAYLIST', `VL${p.id}`)) } },
  ],
});
