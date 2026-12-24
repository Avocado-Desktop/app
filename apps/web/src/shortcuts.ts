import { player } from './player-store.ts';
import { popups } from './popups.ts';
import { likeButtonForItem, press } from './ratings.ts';
import { router, watchHref } from './router.ts';

export function togglePlayerPage() {
  if (router.watching) router.closeWatch();
  else if (player.current) router.navigate(watchHref(player.current.videoId, player.playlistId));
}
const rate = (status: 'LIKE' | 'DISLIKE') => {
  const button = likeButtonForItem(player.current);
  if (button) press(button, status);
};

/** [keys as shown, description, `event.key` values, action] */
export const SHORTCUTS: [shown: string, does: string, keys: string[], run: () => void][] = [
  ['Space or ;', 'Play or pause', [' ', ';'], () => player.toggle()],
  ['J', 'Previous song', ['j'], () => player.previous()],
  ['K', 'Next song', ['k'], () => player.next()],
  ['H or ←', 'Back 10 seconds', ['h', 'ArrowLeft'], () => player.seek(player.position - 10)],
  ['L or →', 'Forward 10 seconds', ['l', 'ArrowRight'], () => player.seek(player.position + 10)],
  ['S', 'Shuffle', ['s'], () => player.shuffle()],
  ['R', 'Change repeat', ['r'], () => player.cycleRepeat()],
  ['=', 'Volume up', ['='], () => player.setVolume(player.volume + 10)],
  ['-', 'Volume down', ['-'], () => player.setVolume(player.volume - 10)],
  ['M', 'Mute', ['m'], () => player.setVolume(player.volume, !player.muted)],
  ['+', 'Like', ['+'], () => rate('LIKE')],
  ['_', 'Dislike', ['_'], () => rate('DISLIKE')],
  ['Q', 'Open or close the player page', ['q', 'i'], togglePlayerPage],
  ['/', 'Search', ['/'], () => window.dispatchEvent(new Event('focus-search'))],
  ['?', 'Show shortcuts', ['?'], () => popups.open({ kind: 'shortcuts' })],
];
const GO: Record<string, string> = { h: '/', e: '/explore', l: '/library' };
export const GO_SHORTCUTS: [string, string][] = [['G then H', 'Go to home'], ['G then E', 'Go to explore'], ['G then L', 'Go to library']];

let going = 0;
export function onKeydown(event: KeyboardEvent) {
  if (event.ctrlKey || event.metaKey || event.altKey || event.defaultPrevented || popups.dialog || popups.menu) return;
  const target = event.composedPath()[0];
  if (target instanceof HTMLElement && target.matches('input:not([type=range]), textarea')) return;
  // Space presses a focused button and arrows move a focused slider or tab
  const onControl = target instanceof HTMLElement && target.matches('button, a, input, [role=tab], [draggable=true]');
  if (onControl && /^( |Arrow)/.test(event.key)) return;
  if (event.key === 'Escape' && router.watching) return router.closeWatch();
  const chord = going > Date.now() - 1000 ? GO[event.key.toLowerCase()] : undefined;
  going = event.key === 'g' ? Date.now() : 0;
  const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
  const run = chord ? () => router.navigate(chord) : SHORTCUTS.find(([, , keys]) => keys.includes(key))?.[3];
  if (!run) return;
  event.preventDefault();
  run();
}
