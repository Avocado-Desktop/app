import { svg, html } from 'lit';

/** iconType → 24×24 path. `f:` paths are filled, the rest are stroked. */
const PATHS: Record<string, string> = {
  PLAY_ARROW: 'f:M8 5.2v13.6a.6.6 0 0 0 .9.5l10.8-6.8a.6.6 0 0 0 0-1L8.900 4.700a.6.6 0 0 0-.9.5z',
  PAUSE: 'f:M7 5h3.400v14H7zM13.600 5H17v14h-3.400z',
  SKIP_NEXT: 'f:M6 5.500v13l9-6.500zM16 5.500h2.500v13H16z',
  SKIP_PREVIOUS: 'f:M18 5.500v13L9 12zM5.500 5.500H8v13H5.500z',
  TAB_HOME: 'M4 11l8-7 8 7v9h-5v-6H9v6H4z',
  TAB_EXPLORE: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM15.500 8.500l-2 5-5 2 2-5z',
  PLAYLIST: 'M4 6h12M4 11h12M4 16h7M15 19a2 2 0 1 0 4 0 2 2 0 0 0-4 0M19 19v-8l2 1',
  SEARCH: 'M10.500 4a6.500 6.500 0 1 0 0 13 6.500 6.500 0 0 0 0-13zM15.500 15.500L20 20',
  MUSIC_SHUFFLE: 'M4 7h3l10 10h3M4 17h3l3-3M14 10l3-3h3M18 4.500L20.500 7 18 9.500M18 14.500l2.500 2.500-2.500 2.500',
  MIX: 'M12 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2M8 8a5.600 5.600 0 0 0 0 8M16 8a5.600 5.600 0 0 1 0 8M5 5a9.900 9.900 0 0 0 0 14M19 5a9.900 9.900 0 0 1 0 14',
  MUSIC_NEW_RELEASE: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 9.500a2.500 2.500 0 1 0 0 5 2.500 2.500 0 0 0 0-5z',
  TRENDING_UP: 'M4 17l6-6 4 4 6-7M15 8h5v5',
  STICKER_EMOTICON: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM9 9.500v.5M15 9.500v.5M8.500 14c1.800 2.600 5.200 2.600 7 0',
  BOOKMARK_BORDER: 'M7 4h10v16l-5-4-5 4z',
  BOOKMARK: 'f:M7 4h10v16l-5-4-5 4z',
  LIBRARY_ADD: 'M7 4h10v16l-5-4-5 4z',
  LIBRARY_SAVED: 'f:M7 4h10v16l-5-4-5 4z',
  INFO_OUTLINE: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v5M12 8v.2',
  CHEVRON_LEFT: 'M15 5l-7 7 7 7',
  CHEVRON_RIGHT: 'M9 5l7 7-7 7',
  LIBRARY_MUSIC: 'M8 4h12v12H8zM4 8v12h12M12.500 12.500V7.500l3 1M10.500 12.500a1 1 0 1 0 2 0 1 1 0 0 0-2 0',
  QUEUE: 'M4 6h16M4 11h16M4 16h9M17 14l4 3-4 3z',
  CLOSE: 'M6 6l12 12M18 6L6 18',
};
// Names the real API uses for the same pictures
const ALIASES: Record<string, string> = { TAB_BOOKMARK: 'LIBRARY_MUSIC' };
export const hasIcon = (type: string | undefined): type is string => !!type && (type in PATHS || type in ALIASES);

export function icon(type: string, size = 22) {
  const path = PATHS[ALIASES[type] ?? type];
  if (!path) return '';
  const filled = path.startsWith('f:');
  return html`<svg viewBox="0 0 24 24" width=${size} height=${size} aria-hidden="true" style="display:block;flex:none">${
    filled ? svg`<path d=${path.slice(2)} fill="currentColor"/>`
      : svg`<path d=${path} fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>`}</svg>`;
}
