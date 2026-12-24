import type { AudioFormat, Endpoint, NextResponse, Node, PlaylistPanel, RendererMap, RendererNode, WatchEndpoint } from '@sdui/innertube-types';
import { post } from './api.ts';
import { router, watchHref } from './router.ts';
import { plain } from './text.ts';
import { toast } from './toast.ts';

export type QueueItem = RendererMap['playlistPanelVideoRenderer'];
export type Repeat = 'NONE' | 'ALL' | 'ONE';
type Tab = RendererMap['tabRenderer'];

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
 * The queue comes from the server's `next` response, the address of each song's audio from `player`.
 * Fires `change` for state and `tick` for mere progress, so rows needn't re-render four times a second.
 */
class PlayerStore extends EventTarget {
  queue: QueueItem[] = [];
  index = -1;
  playing = false;
  loading = false;
  /** Wants to play but is waiting for sound. */
  buffering = false;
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
  #audio = new Audio();
  /** The song `#audio` holds, and what is known about its stream. */
  #loaded: QueueItem | undefined;
  #format: AudioFormat | undefined;
  #opening = 0;
  /** Songs in a row that wouldn't play, so a queue of them doesn't race to its end. */
  #failures = 0;
  #request = 0;

  constructor() {
    super();
    const on = (type: keyof HTMLMediaElementEventMap, run: () => void) =>
      // The element still reports on the last song while the next one is being fetched
      this.#audio.addEventListener(type, () => { if (this.#loaded) run(); });
    on('timeupdate', () => {
      this.position = this.#audio.currentTime;
      this.dispatchEvent(new Event('tick'));
    });
    on('playing', () => {
      this.#failures = 0;
      this.playing = true;
      this.#setBuffering(false);
    });
    on('waiting', () => this.#setBuffering(true));
    // Also paused from outside: media keys, or headphones being unplugged
    on('pause', () => {
      if (!this.#audio.paused || this.#audio.ended || !this.playing) return;
      this.playing = false;
      this.#setBuffering(false);
    });
    on('ended', () => this.#ended());
    on('error', () => this.#failed('This song could not be played.'));
    this.#applyVolume();
    this.#bindMediaKeys();
  }

  get current(): QueueItem | undefined { return this.queue[this.index]; }
  get duration(): number { return Number(this.#format?.approxDurationMs ?? 0) / 1000 || toSeconds(plain(this.current?.lengthText)); }
  /** Seconds of the song there is audio for. */
  get #served() { return Number(this.#format?.servedDurationMs ?? Infinity) / 1000; }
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
    this.#unload();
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
    this.#applyVolume();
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
    const to = Math.min(Math.max(0, seconds), this.duration);
    if (to >= this.#served) return this.#explainCut();
    this.position = to;
    if (this.#loaded) this.#audio.currentTime = to;
    this.#changed();
  }

  #start(index: number, play: boolean) {
    this.index = index;
    this.#unload();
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
  #unload() {
    this.#opening++;
    this.#loaded = undefined;
    this.#format = undefined;
    this.position = 0;
    this.#audio.pause();
    this.#audio.removeAttribute('src');
    this.#audio.load();
  }
  #setPlaying(playing: boolean) {
    this.playing = playing;
    this.buffering = playing && !this.#loaded;
    if (!playing) this.#audio.pause();
    else if (this.#loaded) this.#play();
    else void this.#open();
    this.#changed();
  }
  #play() {
    this.#audio.play().catch((error: unknown) => {
      if (!(error instanceof DOMException) || error.name !== 'NotAllowedError') return; // an `error` event covers the rest
      this.#setPlaying(false);
      toast('Your browser blocked the sound. Press play to start.');
    });
  }
  /** Asks the server where the current song's audio is, and starts it unless paused meanwhile. */
  async #open(): Promise<void> {
    const opening = ++this.#opening;
    const item = this.current!;
    try {
      const { playabilityStatus, streamingData } = await post('player', { videoId: item.videoId });
      if (opening !== this.#opening) return;
      const format = streamingData?.adaptiveFormats.find((f) => f.url && f.mimeType.startsWith('audio/'));
      if (playabilityStatus.status !== 'OK' || !format) throw new Error(playabilityStatus.reason ?? 'This song is not available.');
      this.#format = format;
      this.#audio.src = format.url!;
      if (this.position >= this.#served) this.position = 0;
      this.#audio.currentTime = this.position;
      this.#loaded = item;
      this.#applyVolume();
      this.#describe(item);
      if (this.playing) this.#play();
      this.#changed();
    } catch (error) {
      if (opening === this.#opening) this.#failed(message(error, 'This song could not be played.'));
    }
  }
  #setBuffering(buffering: boolean) {
    this.buffering = buffering;
    this.#changed();
  }
  #explainCut() {
    toast(`YouTube only sends the first ${Math.floor(this.#served)} seconds of this song.`);
  }
  #ended() {
    if (this.repeat === 'ONE') {
      this.seek(0);
      return this.#play();
    }
    if (this.#served < Infinity) this.#explainCut();
    if (this.hasNext) return this.next();
    this.#setPlaying(false);
  }
  /** Skips a song that won't play, but gives up after a few. */
  #failed(reason: string) {
    const wanted = this.playing;
    toast(reason);
    this.#unload();
    if (wanted && ++this.#failures < 3 && this.index < this.queue.length - 1) return this.next();
    this.#failures = 0;
    this.#setPlaying(false);
  }
  /** Turns loud songs down to the common level. Quiet ones stay, as on YouTube: there is no headroom to raise them. */
  #applyVolume() {
    const gain = 10 ** (-Math.max(0, this.#format?.loudnessDb ?? 0) / 20);
    this.#audio.volume = (this.volume / 100) * gain;
    this.#audio.muted = this.muted;
  }
  #describe(item: QueueItem) {
    if (!('mediaSession' in navigator)) return;
    navigator.mediaSession.metadata = new MediaMetadata({
      title: plain(item.title), artist: plain(item.shortBylineText),
      artwork: item.thumbnail.thumbnails.map((t) => ({ src: new URL(t.url, location.href).href, sizes: `${t.width}x${t.height}` })),
    });
  }
  #bindMediaKeys() {
    if (!('mediaSession' in navigator)) return;
    const { mediaSession } = navigator;
    mediaSession.setActionHandler('play', () => { if (this.current) this.#setPlaying(true); });
    mediaSession.setActionHandler('pause', () => this.#setPlaying(false));
    mediaSession.setActionHandler('previoustrack', () => this.previous());
    mediaSession.setActionHandler('nexttrack', () => this.next());
    mediaSession.setActionHandler('seekto', ({ seekTime }) => { if (seekTime !== undefined) this.seek(seekTime); });
  }
  #changed() { this.dispatchEvent(new Event('change')); }
}
export const player = new PlayerStore();
