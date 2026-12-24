import type { Endpoint, NextResponse, Node, PlaylistPanel, RendererMap, RendererNode, WatchEndpoint } from '@sdui/innertube-types';
import { post } from './api.ts';
import { router, watchHref } from './router.ts';
import { plain } from './text.ts';
import { toast } from './toast.ts';

export type QueueItem = RendererMap['playlistPanelVideoRenderer'];
export type Repeat = 'NONE' | 'ALL' | 'ONE';
type Tab = RendererMap['tabRenderer'];

const TICK_MS = 250;
const toSeconds = (length: string) => length.split(':').reduce((total, part) => total * 60 + (Number(part) || 0), 0);
const stored = <T>(key: string, fallback: T): T => {
  try {
    return JSON.parse(localStorage.getItem(key) ?? '') as T;
  } catch {
    return fallback;
  }
};
const itemsOf = (contents: RendererNode[] | undefined) => (contents ?? [])
  .filter((n): n is Node<'playlistPanelVideoRenderer'> => 'playlistPanelVideoRenderer' in n).map((n) => n.playlistPanelVideoRenderer);
const tabsOf = ({ contents: root }: NextResponse): Tab[] => ('singleColumnMusicWatchNextResultsRenderer' in root
  ? root.singleColumnMusicWatchNextResultsRenderer.tabbedRenderer.watchNextTabbedResultsRenderer.tabs.map((t) => t.tabRenderer) : []);
const queueOf = (tabs: Tab[]) => {
  const content = tabs[0]?.content;
  return content && 'musicQueueRenderer' in content ? content.musicQueueRenderer : undefined;
};
/** Stations and long playlists name their continuation differently. */
const nextPage = (panel: PlaylistPanel | undefined) => {
  const next = panel?.continuations?.[0];
  return (next?.nextRadioContinuationData ?? next?.nextContinuationData)?.continuation;
};
const message = (error: unknown, fallback: string) => (error instanceof Error ? error.message : fallback);

/**
 * The queue comes from the server's `next` response. Playback itself is a clock: there is no audio.
 * Fires `change` for state and `tick` for mere progress, so rows needn't re-render four times a second.
 */
class PlayerStore extends EventTarget {
  queue: QueueItem[] = [];
  index = -1;
  playing = false;
  loading = false;
  position = 0;
  playlistId: string | undefined;
  header: RendererMap['musicQueueHeaderRenderer'] | undefined;
  chips: RendererMap['chipCloudRenderer'] | undefined;
  /** Lyrics, Related and so on, valid for `tabsFor`. */
  tabs: Tab[] = [];
  tabsFor: string | undefined;
  repeat: Repeat = 'NONE';
  /** A finite queue can continue into a station; endless ones already do. */
  isInfinite = false;
  autoplay = stored('autoplay', true);
  volume = stored('volume', 100);
  muted = stored('muted', false);

  #continuation: string | undefined;
  #automix: Endpoint | undefined;
  #extending = false;
  #timer: ReturnType<typeof setInterval> | undefined;
  #last = 0;
  #request = 0;

  get current(): QueueItem | undefined { return this.queue[this.index]; }
  get duration(): number { return toSeconds(plain(this.current?.lengthText)); }
  get hasAutomix() { return !!this.#automix; }

  /** Replaces the queue and opens the player page, as every play action in YouTube Music does. */
  async load(endpoint: WatchEndpoint, { play = true, open = true } = {}): Promise<void> {
    const request = ++this.#request;
    this.loading = true;
    this.#changed();
    try {
      const { videoId, playlistId, params } = endpoint;
      const response = await post('next', { videoId, playlistId, params });
      if (request !== this.#request) return;
      const tabs = tabsOf(response);
      const queue = queueOf(tabs);
      const panel = queue?.content?.playlistPanelRenderer;
      const items = itemsOf(panel?.contents);
      if (!items.length) throw new Error('This queue is empty.');
      this.queue = items;
      this.header = queue?.header?.musicQueueHeaderRenderer;
      this.chips = queue?.subHeaderChipCloud?.chipCloudRenderer;
      this.#setSource(panel);
      this.#setTabs(tabs, response);
      const requested = items.findIndex((i) => i.videoId === videoId);
      this.loading = false;
      this.#start(requested >= 0 ? requested : Math.max(0, items.findIndex((i) => i.selected)), play);
      if (open) router.navigate(watchHref(this.current!.videoId, this.playlistId));
    } catch (error) {
      if (request === this.#request) toast(message(error, 'Could not load the queue.'));
    } finally {
      if (request === this.#request) {
        this.loading = false;
        this.#changed();
      }
    }
  }
  #setSource(panel: PlaylistPanel | undefined) {
    this.playlistId = panel?.playlistId;
    this.isInfinite = !!panel?.isInfinite;
    this.#continuation = nextPage(panel);
    this.#automix = panel?.contents.find((n): n is Node<'automixPreviewVideoRenderer'> => 'automixPreviewVideoRenderer' in n)
      ?.automixPreviewVideoRenderer.content.automixPlaylistVideoRenderer?.navigationEndpoint;
  }
  #setTabs(tabs: Tab[], response: NextResponse) {
    this.tabs = tabs.slice(1);
    this.tabsFor = response.currentVideoEndpoint?.watchEndpoint?.videoId;
  }

  /** A station chip: keeps what is playing and replaces what comes after. */
  async retune(endpoint: WatchEndpoint): Promise<void> {
    const request = ++this.#request;
    const { current } = this;
    if (!current) return;
    try {
      const response = await post('next', { playlistId: endpoint.playlistId, params: endpoint.params });
      if (request !== this.#request) return;
      const queue = queueOf(tabsOf(response));
      const panel = queue?.content?.playlistPanelRenderer;
      this.queue = [...this.queue.slice(0, this.index + 1), ...itemsOf(panel?.contents).filter((i) => i.videoId !== this.current?.videoId)];
      this.chips = queue?.subHeaderChipCloud?.chipCloudRenderer ?? this.chips;
      this.#setSource(panel);
      this.#changed();
    } catch (error) {
      toast(message(error, 'Could not change the station.'));
    }
  }

  /** Fetches the tabs again once another song is on. */
  async refreshTabs(): Promise<void> {
    const videoId = this.current?.videoId;
    if (!videoId || this.tabsFor === videoId) return;
    this.tabsFor = videoId;
    this.tabs = [];
    this.#changed();
    const response = await post('next', { videoId, playlistId: this.playlistId }).catch(() => undefined);
    // A recorded response may be about a different song of the same playlist
    if (!response || this.current?.videoId !== videoId || response.currentVideoEndpoint?.watchEndpoint?.videoId !== videoId) return;
    this.#setTabs(tabsOf(response), response);
    this.#changed();
  }

  /** Whether playing this endpoint would mean what is already on. */
  matches(endpoint: Endpoint | undefined): boolean {
    if (!this.current || !endpoint) return false;
    if (endpoint.watchPlaylistEndpoint) return endpoint.watchPlaylistEndpoint.playlistId === this.playlistId;
    return !!endpoint.watchEndpoint?.videoId && endpoint.watchEndpoint.videoId === this.current.videoId;
  }

  insert(items: QueueItem[], next: boolean) {
    if (!items.length) return;
    // Copies, because the queue tells its rows apart by identity
    const copies = items.map((i) => ({ ...i, selected: false }));
    const at = next ? this.index + 1 : this.queue.length;
    this.queue = [...this.queue.slice(0, at), ...copies, ...this.queue.slice(at)];
    if (this.index < 0) this.#start(0, true);
    else this.#changed();
  }
  remove(item: QueueItem) {
    const at = this.queue.indexOf(item);
    if (at < 0) return;
    const wasCurrent = at === this.index;
    this.queue = this.queue.filter((i) => i !== item);
    if (at < this.index) this.index--;
    if (!wasCurrent) return this.#changed();
    if (this.queue.length) return this.#start(Math.min(at, this.queue.length - 1), this.playing);
    this.index = -1;
    this.#setPlaying(false);
    router.closeWatch();
  }
  move(item: QueueItem, to: number) {
    const { current } = this;
    const rest = this.queue.filter((i) => i !== item);
    if (rest.length === this.queue.length) return;
    rest.splice(Math.min(Math.max(0, to), rest.length), 0, item);
    this.queue = rest;
    this.index = rest.indexOf(current!);
    this.#changed();
  }
  /** Moves the current song to the top and mixes up the rest. */
  shuffle() {
    const { current } = this;
    if (!current) return;
    const rest = this.queue.filter((i) => i !== current);
    for (let i = rest.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [rest[i], rest[j]] = [rest[j]!, rest[i]!];
    }
    this.queue = [current, ...rest];
    this.index = 0;
    toast('Queue shuffled');
    this.#changed();
  }
  cycleRepeat() {
    this.repeat = this.repeat === 'NONE' ? 'ALL' : this.repeat === 'ALL' ? 'ONE' : 'NONE';
    this.#changed();
  }
  setAutoplay(on: boolean) {
    this.autoplay = on;
    localStorage.setItem('autoplay', String(on));
    void this.#extend();
    this.#changed();
  }
  setVolume(volume: number, muted = false) {
    this.volume = Math.min(100, Math.max(0, volume));
    this.muted = muted;
    localStorage.setItem('volume', String(this.volume));
    localStorage.setItem('muted', String(muted));
    this.#changed();
  }

  jump(item: QueueItem) {
    const index = this.queue.indexOf(item);
    if (index >= 0) this.#start(index, true);
  }
  toggle() { if (this.current) this.#setPlaying(!this.playing); }
  get hasNext() { return this.index < this.queue.length - 1 || (this.repeat === 'ALL' && this.queue.length > 0); }
  next() {
    if (this.index < this.queue.length - 1) this.#start(this.index + 1, true);
    else if (this.repeat === 'ALL') this.#start(0, true);
  }
  /** Like most players: restarts the song unless it has only just begun. */
  previous() { this.position > 3 || this.index <= 0 ? this.seek(0) : this.#start(this.index - 1, true); }
  seek(seconds: number) {
    if (!this.current) return;
    this.position = Math.min(Math.max(0, seconds), this.duration);
    this.#changed();
  }

  #start(index: number, play: boolean) {
    this.index = index;
    this.position = 0;
    this.#setPlaying(play);
    if (router.watching && this.current) router.navigate(watchHref(this.current.videoId, this.playlistId), { replace: true });
    void this.#extend();
  }
  get hasMore() { return !!this.#continuation; }
  /** The listener scrolled to the end of the queue. */
  loadMore() { if (this.#continuation) void this.#extend(true); }
  /** Near the end, asks the server for more songs. */
  async #extend(now = false) {
    const wanted = this.#continuation || (this.autoplay && this.#automix);
    if (!wanted || this.#extending || (!now && this.index < this.queue.length - 3)) return;
    this.#extending = true;
    const request = this.#request;
    try {
      const panel = this.#continuation
        ? (await post('next', { continuation: this.#continuation })).continuationContents?.playlistPanelContinuation
        : queueOf(tabsOf(await post('next', this.#automix!.watchPlaylistEndpoint ?? this.#automix!.watchEndpoint ?? {})))?.content?.playlistPanelRenderer;
      if (request !== this.#request) return;
      const recent = new Set(this.queue.slice(-15).map((i) => i.videoId));
      this.#continuation = nextPage(panel);
      this.queue = [...this.queue, ...itemsOf(panel?.contents).filter((i) => !recent.has(i.videoId)).map((i) => ({ ...i, selected: false }))];
      this.#changed();
    } catch {
      // Nothing more to add: the queue simply ends
      this.#continuation = undefined;
      this.#automix = undefined;
    } finally {
      this.#extending = false;
    }
  }
  #setPlaying(playing: boolean) {
    clearInterval(this.#timer);
    this.playing = playing;
    if (playing) {
      this.#last = performance.now();
      this.#timer = setInterval(() => this.#tick(), TICK_MS);
    }
    this.#changed();
  }
  #tick() {
    // Measured, not counted: background tabs throttle intervals
    const now = performance.now();
    this.position += (now - this.#last) / 1000;
    this.#last = now;
    if (this.position < this.duration) return void this.dispatchEvent(new Event('tick'));
    if (this.repeat === 'ONE') return this.seek(0);
    if (this.hasNext) return this.next();
    this.position = this.duration;
    this.#setPlaying(false);
  }
  #changed() { this.dispatchEvent(new Event('change')); }
}
export const player = new PlayerStore();
