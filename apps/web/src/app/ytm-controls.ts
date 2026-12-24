/** Pieces shared by the player bar and the phone player page. */
import { LitElement, css, html, nothing } from 'lit';
import { property, state } from 'lit/decorators.js';
import { icon } from '../icons.ts';
import { player } from '../player-store.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText } from '../text.ts';

export const clock = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
export const REPEAT_LABELS = { NONE: 'Repeat off', ALL: 'Repeat all', ONE: 'Repeat one' } as const;

/** Its thickness and thumb come from --seek-* so both places can share it. */
class Seek extends LitElement {
  /** Show the time under the pointer. */
  @property({ type: Boolean }) preview = false;
  @state() private hover: { x: number; time: number } | undefined;

  constructor() {
    super();
    new StoreController(this, player, 'change', 'tick');
  }
  static override styles = [shared, css`
    :host { display: block; }
    output { position: absolute; bottom: 100%; padding: 4px 8px; border-radius: 2px; background: var(--bar); font-size: 12px; transform: translateX(-50%); pointer-events: none; }
    input { display: block; width: 100%; height: 16px; margin: 0; appearance: none; background: none; cursor: pointer; --h: var(--seek-h, 2px); }
    :host(:hover) input, input:focus-visible { --h: 4px; }
    input::-moz-range-track { height: var(--h); background: var(--fill-strong); }
    input::-moz-range-progress { height: var(--h); background: var(--seek-color, var(--accent)); }
    input::-moz-range-thumb { width: 12px; height: 12px; border: 0; border-radius: 50%; background: var(--seek-color, var(--accent)); opacity: var(--seek-thumb, 0); }
    input::-webkit-slider-runnable-track { height: var(--h); background: linear-gradient(to right, var(--seek-color, var(--accent)) var(--done), var(--fill-strong) var(--done)); }
    input::-webkit-slider-thumb { appearance: none; width: 12px; height: 12px; margin-top: calc((var(--h) - 12px) / 2); border-radius: 50%; background: var(--seek-color, var(--accent)); opacity: var(--seek-thumb, 0); }
    :host(:hover) input, input:focus-visible { --seek-thumb: 1; }
  `];
  private onMove(event: PointerEvent) {
    if (!this.preview || event.pointerType === 'touch') return;
    const { left, width } = this.getBoundingClientRect();
    const share = Math.min(1, Math.max(0, (event.clientX - left) / width));
    // Kept clear of the window's edges
    this.hover = { x: Math.min(Math.max(share * width, 24), width - 24), time: share * player.duration };
  }
  override render() {
    const { position, duration } = player;
    return html`${this.hover ? html`<output style="left:${this.hover.x}px">${clock(this.hover.time)}</output>` : nothing}<input type="range" min="0" max=${duration || 1} step="1" .value=${String(Math.floor(position))} aria-label="Seek"
      aria-valuetext="${clock(position)} of ${clock(duration)}" style="--done:${duration ? (position / duration) * 100 : 0}%"
      @pointermove=${this.onMove} @pointerleave=${() => { this.hover = undefined; }} @input=${(e: Event) => player.seek(Number((e.target as HTMLInputElement).value))}>`;
  }
}
customElements.define('ytm-seek', Seek);

class Clock extends LitElement {
  constructor() {
    super();
    new StoreController(this, player, 'change', 'tick');
  }
  override createRenderRoot() { return this; }
  override render() { return html`${clock(player.position)} / ${clock(player.duration)}`; }
}
customElements.define('ytm-clock', Clock);

class Transport extends LitElement {
  constructor() {
    super();
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    :host { display: flex; align-items: center; justify-content: var(--transport-justify, center); gap: 16px; }
    .icon-button { width: 48px; height: 48px; }
    .main { width: var(--main-size, 48px); height: var(--main-size, 48px); background: var(--main-bg, var(--fill)); color: var(--main-fg, var(--text)); }
    .main:hover:not(:disabled) { background: var(--main-bg, var(--fill-strong)); }
    .on { color: var(--accent); }
  `];
  override render() {
    const { current, playing, repeat } = player;
    const act = (run: () => void) => (e: Event) => { e.stopPropagation(); run(); };
    const button = (name: string, label: string, run: () => void, className = '', size = 24, disabled = !current) =>
      html`<button type="button" class="icon-button ${className}" aria-label=${label} title=${label} ?disabled=${disabled} @click=${act(run)}>${icon(name, size)}</button>`;
    return html`
      ${button('MUSIC_SHUFFLE', 'Shuffle', () => player.shuffle())}
      ${button('SKIP_PREVIOUS', 'Previous', () => player.previous(), '', 28)}
      ${player.loading || player.buffering ? html`<div class="icon-button main"><div class="spinner"></div></div>`
        : button(playing ? 'PAUSE' : 'PLAY_ARROW', playing ? 'Pause' : 'Play', () => player.toggle(), 'main', 30)}
      ${button('SKIP_NEXT', 'Next', () => player.next(), '', 28, !player.hasNext)}
      ${button(repeat === 'ONE' ? 'REPEAT_ONE' : 'REPEAT', REPEAT_LABELS[repeat], () => player.cycleRepeat(), repeat === 'NONE' ? '' : 'on')}`;
  }
}
customElements.define('ytm-transport', Transport);

class PhoneControls extends LitElement {
  constructor() {
    super();
    new StoreController(this, player, 'change', 'tick');
  }
  static override styles = [shared, css`
    :host { padding: 16px 32px; --seek-color: #fff; --seek-thumb: 1; --transport-justify: space-between; --main-size: 72px; --main-bg: #fff; --main-fg: #030303; }
    h2 { font-size: 24px; }
    .by { margin: 8px 0 20px; }
    .times { display: flex; justify-content: space-between; font-size: 12px; margin: 4px 0 20px; }
    ytm-transport { gap: 0; }
  `];
  override render() {
    const { current } = player;
    if (!current) return nothing;
    return html`<h2 class="clip">${plain(current.title)}</h2>
      <div class="by muted clip">${renderText(current.longBylineText)}</div>
      <ytm-seek></ytm-seek>
      <div class="times muted"><span>${clock(player.position)}</span><span>${clock(player.duration)}</span></div>
      <ytm-transport></ytm-transport>`;
  }
}
customElements.define('ytm-phone-controls', PhoneControls);
