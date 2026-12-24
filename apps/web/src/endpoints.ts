/** Turns the endpoint objects inside responses into behaviour. */
import { html, type TemplateResult } from 'lit';
import { ifDefined } from 'lit/directives/if-defined.js';
import type { Endpoint, LikeTarget } from '@sdui/innertube-types';
import { post } from './api.ts';
import { library } from './library-store.ts';
import { player, type QueueItem } from './player-store.ts';
import { popups } from './popups.ts';
import { hrefFor, router } from './router.ts';
import { toast } from './toast.ts';

async function queueItems(target: LikeTarget): Promise<QueueItem[]> {
  try {
    const { queueDatas } = await post('music/get_queue', { videoIds: target.videoId ? [target.videoId] : undefined, playlistId: target.playlistId });
    return queueDatas.map((d) => d.content.playlistPanelVideoRenderer);
  } catch (error) {
    toast(error instanceof Error ? error.message : 'Could not load those songs.');
    return [];
  }
}

/** The declared keys only: `Endpoint` also has an index signature for ones we don't know. */
type Known = keyof { [K in keyof Endpoint as string extends K ? never : K]: true };
type Handlers = { [K in Known]?: (value: NonNullable<Endpoint[K]>, item?: QueueItem) => void };
/** Checked in this order: a signed-out prompt outranks the action it stands in for. */
const handlers = {
  modalEndpoint: ({ modal }) => popups.open({ kind: 'prompt', ...modal.modalWithTitleAndButtonRenderer }),
  watchEndpoint: (e) => void player.load(e),
  watchPlaylistEndpoint: (e) => void player.load(e),
  urlEndpoint: ({ url }) => { if (/^https?:/.test(url)) window.open(url, '_blank', 'noopener'); },
  likeEndpoint: ({ target, status }) => void library.rate(target, status),
  subscribeEndpoint: ({ channelIds }) => void library.write(() => post('subscription/subscribe', { channelIds }), 'Subscription added'),
  unsubscribeEndpoint: ({ channelIds }) => void library.write(() => post('subscription/unsubscribe', { channelIds }), 'Subscription removed'),
  queueAddEndpoint: async ({ queueTarget, queueInsertPosition }) => {
    const next = queueInsertPosition === 'INSERT_AFTER_CURRENT_VIDEO';
    const items = await queueItems(queueTarget);
    if (!items.length) return;
    player.insert(items, next);
    toast(`${items.length === 1 ? 'Song' : `${items.length} songs`} ${next ? 'will play next' : 'added to queue'}`);
  },
  removeFromQueueEndpoint: (_, item) => { if (item) player.remove(item); },
  queueUpdateCommand: ({ fetchContentsCommand }) => { if (fetchContentsCommand?.watchEndpoint) void player.retune(fetchContentsCommand.watchEndpoint); },
  saveQueueToPlaylistCommand: () => popups.open({ kind: 'add', videoIds: [...new Set(player.queue.map((i) => i.videoId))] }),
  addToPlaylistEndpoint: async (target) => {
    const videoIds = target.videoId ? [target.videoId] : (await queueItems(target)).map((i) => i.videoId);
    if (videoIds.length) popups.open({ kind: 'add', videoIds });
  },
  createPlaylistEndpoint: ({ videoIds }) => popups.open({ kind: 'create', videoIds: videoIds ?? [] }),
  playlistEditorEndpoint: ({ playlistId }) => popups.open({ kind: 'edit', playlistId }),
  deletePlaylistEndpoint: ({ playlistId }) => popups.open({ kind: 'delete', playlistId }),
  playlistEditEndpoint: (edit) => void library.write(() => post('browse/edit_playlist', edit), 'Playlist updated'),
  shareEntityEndpoint: ({ serializedShareEntity }) => popups.open({ kind: 'share', entity: serializedShareEntity }),
} satisfies Handlers;

/** `item` is the queue row the endpoint came from, if any: a song can be queued twice. */
export function dispatch(endpoint: Endpoint | undefined, item?: QueueItem): void {
  if (!endpoint) return;
  const href = hrefFor(endpoint);
  if (href) return router.navigate(href);
  for (const [key, handle] of Object.entries(handlers)) {
    if (endpoint[key]) return (handle as (value: unknown, item?: QueueItem) => void)(endpoint[key], item);
  }
  if (endpoint.signInEndpoint) return toast('Avocado has no accounts. Your library in Catalog mode is saved on this computer.');
  toast(`Not implemented: ${Object.keys(endpoint).find((k) => /(Endpoint|Command)$/.test(k)) ?? 'unknown endpoint'}`);
}

/** A real anchor for pages, so it can be opened in a new tab; a button for actions. */
export function link(endpoint: Endpoint, content: unknown, className = 'link', label?: string): TemplateResult {
  const href = hrefFor(endpoint);
  const activate = (event: MouseEvent) => {
    event.stopPropagation();
    if (href && (event.ctrlKey || event.metaKey || event.shiftKey || event.button !== 0)) return;
    event.preventDefault();
    dispatch(endpoint);
  };
  return href
    ? html`<a class=${className} href=${href} aria-label=${ifDefined(label)} @click=${activate}>${content}</a>`
    : html`<button type="button" class=${className} aria-label=${ifDefined(label)} @click=${activate}>${content}</button>`;
}
