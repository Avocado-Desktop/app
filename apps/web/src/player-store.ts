import type { Endpoint, Node, RendererMap, WatchEndpoint } from '@sdui/innertube-types';
import { post } from './api.ts';
import { plain } from './text.ts';
import { toast } from './toast.ts';

export type QueueItem = RendererMap['playlistPanelVideoRenderer'];

const TICK_MS = 250;
const toSeconds = (length: string) => length.split(':').reduce((total, part) => total * 60 + (Number(part) || 0), 0);

/** The queue comes from the server's `next` response. Playback itself is a clock: there is no audio. */
class PlayerStore extends EventTarget {
  queue: QueueItem[] = [];
  index = -1;
  playing = false;
  loading = false;
  position = 0;
  playlistId: string | undefined;
  header: RendererMap['musicQueueHeaderRenderer'] | undefined;
  #timer: ReturnType<typeof setInterval> | undefined;
  #last = 0;
  #request = 0;

  get current(): QueueItem | undefined { return this.queue[this.index]; }
  get duration(): number { return toSeconds(plain(this.current?.lengthText)); }

  async load(endpoint: WatchEndpoint): Promise<void> {
    const request = ++this.#request;
    this.loading = true;
    this.#changed();
    try {
      const response = await post('next', { videoId: endpoint.videoId, playlistId: endpoint.playlistId, params: endpoint.params });
      if (request !== this.#request) return;
      const root = response.contents;
      const tabs = 'singleColumnMusicWatchNextResultsRenderer' in root
        ? root.singleColumnMusicWatchNextResultsRenderer.tabbedRenderer.watchNextTabbedResultsRenderer.tabs : [];
      const content = tabs[0]?.tabRenderer.content;
      const queue = content && 'musicQueueRenderer' in content ? content.musicQueueRenderer : undefined;
      const panel = queue?.content?.playlistPanelRenderer;
      const items = (panel?.contents ?? [])
        .filter((n): n is Node<'playlistPanelVideoRenderer'> => 'playlistPanelVideoRenderer' in n)
        .map((n) => n.playlistPanelVideoRenderer);
      if (!items.length) {
        toast('This queue was not captured. Try the playlist that is in the fixtures.');
        return;
      }
      const requested = items.findIndex((i) => i.videoId === endpoint.videoId);
      this.queue = items;
      this.playlistId = panel?.playlistId;
      this.header = queue?.header?.musicQueueHeaderRenderer;
      this.#start(requested >= 0 ? requested : Math.max(0, items.findIndex((i) => i.selected)));
    } catch (error) {
      if (request === this.#request) toast(error instanceof Error ? error.message : 'Could not load the queue.');
    } finally {
      if (request === this.#request) {
        this.loading = false;
        this.#changed();
      }
    }
  }

  /** Whether playing this endpoint would mean what is already on. */
  matches(endpoint: Endpoint | undefined): boolean {
    if (!this.current || !endpoint) return false;
    if (endpoint.watchPlaylistEndpoint) return endpoint.watchPlaylistEndpoint.playlistId === this.playlistId;
    return !!endpoint.watchEndpoint?.videoId && endpoint.watchEndpoint.videoId === this.current.videoId;
  }

  jump(item: QueueItem) {
    const index = this.queue.indexOf(item);
    if (index >= 0) this.#start(index);
  }
  toggle() { if (this.current) this.#setPlaying(!this.playing); }
  next() { if (this.index < this.queue.length - 1) this.#start(this.index + 1); }
  /** Like most players: restarts the song unless it has only just begun. */
  previous() { this.position > 3 || this.index === 0 ? this.seek(0) : this.#start(this.index - 1); }
  seek(seconds: number) {
    this.position = Math.min(Math.max(0, seconds), this.duration);
    this.#changed();
  }

  #start(index: number) {
    this.index = index;
    this.position = 0;
    this.#setPlaying(true);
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
    if (this.position < this.duration) return this.#changed();
    if (this.index < this.queue.length - 1) return this.#start(this.index + 1);
    this.position = this.duration;
    this.#setPlaying(false);
  }
  #changed() { this.dispatchEvent(new Event('change')); }
}
export const player = new PlayerStore();
