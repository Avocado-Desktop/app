import { LitElement, css, html, nothing, type PropertyValues } from 'lit';
import { property, state } from 'lit/decorators.js';
import { repeat } from 'lit/directives/repeat.js';
import { icon } from '../icons.ts';
import { player, type QueueItem } from '../player-store.ts';
import { popups } from '../popups.ts';
import { Renderer, register, renderList, renderNode } from '../registry.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, thumbUrl } from '../text.ts';

class QueueRow extends Renderer<'playlistPanelVideoRenderer'> {
  constructor() {
    super();
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    :host { display: block; }
    .row { display: flex; align-items: center; gap: 16px; height: 57px; padding: 0 8px; border-bottom: 1px solid var(--line); cursor: grab; }
    .row:hover { background: rgb(255 255 255 / 0.05); }
    :host([current]) .row { background: var(--fill); }
    .art { position: relative; width: 32px; height: 32px; flex: none; border-radius: 2px; overflow: hidden; }
    img { width: 100%; height: 100%; object-fit: contain; }
    .play { position: absolute; inset: 0; display: grid; place-items: center; background: rgb(0 0 0 / 0.6); opacity: 0; }
    .row:hover .play, .play:focus-visible, :host([current]) .play { opacity: 1; }
    .text { flex: 1; min-width: 0; display: grid; gap: 4px; }
    .title { font-weight: 500; }
    ytm-menu { display: none; --menu-size: 36px; }
    .row:hover ytm-menu, .row:focus-within ytm-menu { display: inline-flex; }
    .row:hover .length, .row:focus-within .length { display: none; }
    @media (hover: none) { ytm-menu { display: inline-flex; } .length { display: none; } }
  `];
  private onKeydown(event: KeyboardEvent) {
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (!event.altKey || !step) return;
    event.preventDefault();
    player.move(this.data, player.queue.indexOf(this.data) + step);
  }
  override render() {
    const d = this.data;
    const current = player.current === d;
    const pausing = current && player.playing;
    this.toggleAttribute('current', current);
    const activate = () => (current ? player.toggle() : player.jump(d));
    return html`<div class="row" @dblclick=${activate} @contextmenu=${(e: MouseEvent) => popups.contextMenu(e, d.menu)} @keydown=${this.onKeydown}
      @click=${() => { if (matchMedia('(hover: none)').matches) activate(); }}>
      <div class="art"><img src=${thumbUrl(d.thumbnail.thumbnails, 60) ?? ''} alt="" loading="lazy" draggable="false">
        <button type="button" class="play" aria-label="${pausing ? 'Pause' : 'Play'} ${plain(d.title)}" aria-current=${current ? 'true' : 'false'}
          title="Alt+↑ or Alt+↓ moves this song" @click=${(e: Event) => { e.stopPropagation(); activate(); }}>${icon(pausing ? 'PAUSE' : 'PLAY_ARROW')}</button></div>
      <div class="text"><div class="title clip">${plain(d.title)}</div><div class="muted clip">${plain(d.shortBylineText)}</div></div>
      ${renderNode(d.menu)}
      <span class="length muted">${plain(d.lengthText)}</span>
    </div>`;
  }
}
register('playlistPanelVideoRenderer', 'ytm-queue-item', QueueRow);

class Queue extends LitElement {
  /** Set while the player page is showing, so the current song can be brought into view. */
  @property({ attribute: false }) active = false;
  @state() private dragged: QueueItem | undefined;
  /** The gap a dragged row would land in, counted in rows from the top. */
  @state() private gap = -1;
  private shown: QueueItem | undefined;

  constructor() {
    super();
    new StoreController(this, player);
  }
  private end = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting)) player.loadMore(); }, { rootMargin: '400px' });
  override disconnectedCallback() {
    super.disconnectedCallback();
    this.end.disconnect();
  }
  static override styles = [shared, css`
    :host { display: block; }
    header { display: flex; align-items: center; gap: 12px; height: 38px; margin-bottom: 16px; }
    header > div { flex: 1; min-width: 0; font-size: 14px; }
    header .from { font-size: 12px; margin-bottom: 4px; }
    header .name { font-weight: 500; }
    .save { flex: none; font-weight: 500; --chip-r: 18px; --chip-h: 32px; --chip-bg: #f1f1f1; --chip-hover: #d9d9d9; --chip-fg: #0f0f0f; }
    .chips { margin-bottom: 18px; --chip-h: 32px; }
    .autoplay { display: flex; align-items: center; gap: 12px; padding: 0 8px; margin-bottom: 16px; font-size: 14px; font-weight: 500; cursor: pointer; }
    .autoplay span { flex: 1; }
    .autoplay small { display: block; margin-top: 6px; font-size: 12px; font-weight: 400; }
    .autoplay input { appearance: none; position: relative; width: 36px; height: 14px; margin: 0 4px 0 0; border-radius: 7px; background: var(--fill-strong); cursor: pointer; }
    .autoplay input::after { content: ''; position: absolute; top: -3px; left: 0; width: 20px; height: 20px; border-radius: 50%; background: #bbb; transition: left 0.15s; }
    .autoplay input:checked { background: color-mix(in srgb, var(--accent) 40%, transparent); }
    .autoplay input:checked::after { left: 16px; background: var(--accent); }
    .slot { position: relative; }
    .slot.above::before, .slot.below::after { content: ''; position: absolute; z-index: 1; left: 0; right: 0; height: 2px; background: var(--accent); }
    .slot.above::before { top: -1px; }
    .slot.below::after { bottom: -1px; }
    .slot.dragged { opacity: 0.4; }
  `];
  override updated(changed: PropertyValues<this>) {
    this.end.disconnect();
    const end = this.renderRoot.querySelector('.end');
    if (this.active && end) this.end.observe(end);
    if (!this.active || (this.shown === player.current && !changed.has('active'))) return;
    this.shown = player.current;
    // There the queue scrolls together with the artwork, which should stay in view
    if (matchMedia('(min-width: 616px) and (max-width: 935px)').matches) return;
    this.renderRoot.querySelectorAll('.slot')[player.index]?.scrollIntoView({ block: 'center' });
  }
  private onDragOver(event: DragEvent, index: number) {
    if (!this.dragged) return;
    event.preventDefault();
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    this.gap = event.clientY < box.top + box.height / 2 ? index : index + 1;
  }
  private drop(event: DragEvent) {
    if (!this.dragged) return;
    event.preventDefault();
    const from = player.queue.indexOf(this.dragged);
    player.move(this.dragged, this.gap > from ? this.gap - 1 : this.gap);
    this.endDrag();
  }
  private endDrag() {
    this.dragged = undefined;
    this.gap = -1;
  }
  override render() {
    const { header, chips, queue } = player;
    return html`
      <header><div><div class="from muted">${plain(header?.title) || 'Playing from'}</div><div class="name clip">${plain(header?.subtitle) || 'Queue'}</div></div>
        <div class="save">${renderList(header?.buttons)}</div></header>
      ${chips ? html`<div class="chips">${renderNode({ chipCloudRenderer: chips })}</div>` : nothing}
      ${player.hasAutomix ? html`<label class="autoplay"><span>Autoplay<small class="muted">Add similar content to the end of the queue</small></span>
        <input type="checkbox" role="switch" .checked=${player.autoplay} @change=${(e: Event) => player.setAutoplay((e.target as HTMLInputElement).checked)}></label>` : nothing}
      <div role="list" @drop=${this.drop} @dragend=${this.endDrag}>${repeat(queue, (item) => item, (item, i) => html`
        <div role="listitem" draggable="true" class="slot ${item === this.dragged ? 'dragged' : ''} ${this.gap === i ? 'above' : this.gap === queue.length && i === queue.length - 1 ? 'below' : ''}"
          @dragstart=${(e: DragEvent) => { this.dragged = item; e.dataTransfer!.effectAllowed = 'move'; e.dataTransfer!.setData('text/plain', plain(item.title)); }}
          @dragover=${(e: DragEvent) => this.onDragOver(e, i)}>${renderNode({ playlistPanelVideoRenderer: item })}</div>`)}</div>
      ${player.hasMore ? html`<div class="end" style="height:1px"></div>` : nothing}`;
  }
}
customElements.define('ytm-queue', Queue);
