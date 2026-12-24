import { LitElement, css, html, nothing } from 'lit';
import { state } from 'lit/decorators.js';
import { icon } from '../icons.ts';
import { library } from '../library-store.ts';
import { player } from '../player-store.ts';
import { popups } from '../popups.ts';
import { likeButtonForItem, press } from '../ratings.ts';
import { renderNode } from '../registry.ts';
import { router } from '../router.ts';
import { togglePlayerPage } from '../shortcuts.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText, thumbUrl } from '../text.ts';
import { REPEAT_LABELS } from './ytm-controls.ts';

const own = (e: Event) => e.stopPropagation();

class PlayerBar extends LitElement {
  /** Below 1150px the volume, repeat and shuffle controls fold away behind a button. */
  @state() private expanded = false;

  constructor() {
    super();
    new StoreController(this, player);
    new StoreController(this, library);
    new StoreController(this, router);
  }
  static override styles = [shared, css`
    .bar {
      position: fixed; z-index: 4; inset: auto 0 var(--pivot-h); height: var(--player-h); display: grid;
      grid-template-columns: minmax(max-content, 1fr) minmax(0, auto) minmax(max-content, 1fr);
      align-items: center; padding-right: var(--scrollbar, 0px); background: var(--bar); cursor: pointer; animation: rise 0.3s var(--ease);
    }
    @keyframes rise { from { transform: translateY(100%); } }
    ytm-seek { position: absolute; inset: -7px 0 auto; }
    .bar:hover ytm-seek { --seek-thumb: 1; }
    .icon-button { width: 36px; height: 36px; }
    .icon-button:hover:not(:disabled) { background: var(--fill-strong); }

    .left { display: flex; align-items: center; gap: 12px; padding-left: 8px; }
    .left .play { width: 52px; height: 52px; }
    ytm-clock { font-size: 12px; color: #aaa; font-variant-numeric: tabular-nums; white-space: nowrap; }

    .middle { display: flex; align-items: center; min-width: 0; padding: 0 16px; }
    .art { flex: none; margin-right: 16px; }
    .art img { display: block; height: 40px; min-width: 40px; max-width: 71px; object-fit: cover; border-radius: 2px; }
    .text { min-width: 0; line-height: 19px; }
    .title { font-weight: 500; }
    .buttons { display: flex; align-items: center; flex: none; margin-left: 8px; }
    .rate { display: flex; gap: 2px; margin-right: 16px; }
    ytm-menu { --menu-size: 36px; }

    .right { display: flex; align-items: center; justify-content: end; gap: 8px; padding-right: 4px; }
    .extras { display: flex; align-items: center; gap: 12px; color: #909090; }
    .extras .on { color: var(--text); }
    .extras input { width: 100px; margin: 0 -8px 0 0; padding: 0 16px; height: 32px; appearance: none; background: none; opacity: 0; transition: opacity 0.2s; cursor: pointer; }
    .extras input::-moz-range-track { height: 2px; background: #909090; }
    .extras input::-moz-range-progress { height: 2px; background: #fff; }
    .extras input::-moz-range-thumb { width: 12px; height: 12px; border: 0; border-radius: 50%; background: #fff; }
    .extras input::-webkit-slider-runnable-track { height: 2px; background: linear-gradient(to right, #fff var(--level), #909090 var(--level)); }
    .extras input::-webkit-slider-thumb { appearance: none; width: 12px; height: 12px; margin-top: -5px; border-radius: 50%; background: #fff; }
    .extras:hover input, .extras input:focus-visible { opacity: 1; }
    .expand { display: none; color: #909090; transform: rotate(90deg); }
    .toggle { transform: rotate(180deg); transition: transform 0.3s ease-in-out; }
    .toggle[aria-expanded='true'] { transform: none; }
    .phone { display: none; }

    @media (max-width: 1149px) {
      .expand { display: inline-grid; }
      .extras { display: none; }
      .extras.expanded { display: flex; position: absolute; z-index: 1; right: 40px; gap: 8px; padding: 0 12px 0 8px; background: var(--bar); cursor: default; }
      .extras input { opacity: 1; }
    }
    @media (max-width: 935px) {
      .left { gap: 8px; padding-left: 4px; }
      .art, .rate, ytm-clock { display: none; }
      .text { font-size: 14px; line-height: 17px; }
    }
    @media (max-width: 615px) {
      .bar { display: flex; justify-content: space-between; }
      .left, .right, .buttons { display: none; }
      .middle { padding: 0 0 0 16px; }
      .art { display: block; }
      .art img { width: 48px; height: 48px; }
      .text { line-height: 21px; }
      .phone { display: flex; align-items: center; padding-right: 4px; }
      .phone .icon-button { width: 48px; height: 48px; }
      ytm-seek { pointer-events: none; }
    }
  `];

  override connectedCallback() {
    super.connectedCallback();
    addEventListener('click', this.onOutsideClick);
  }
  override disconnectedCallback() {
    super.disconnectedCallback();
    removeEventListener('click', this.onOutsideClick);
  }
  private onOutsideClick = (event: Event) => {
    const extras = this.renderRoot.querySelector('.extras');
    if (this.expanded && extras && !event.composedPath().includes(extras)) this.expanded = false;
  };

  override render() {
    const { current, volume, muted, playing, repeat } = player;
    if (!current) return nothing;
    const rating = likeButtonForItem(current);
    const status = rating && library.status(rating);
    const open = router.watching;
    const button = (glyph: string, label: string, run: () => void, { size = 24, className = '', disabled = false } = {}) => html`<button type="button"
      class="icon-button ${className}" aria-label=${label} title=${label} ?disabled=${disabled} @click=${run}>${icon(glyph, size)}</button>`;
    const thumb = (wanted: 'LIKE' | 'DISLIKE', label: string) => html`<button type="button" class="icon-button" aria-label=${label} title=${label}
      aria-pressed=${status === wanted ? 'true' : 'false'} @click=${() => press(rating!, wanted)}>${icon(status === wanted ? `${wanted}_ON` : wanted)}</button>`;
    const play = (size: number) => (player.loading || player.buffering ? html`<div class="icon-button play"><div class="spinner"></div></div>`
      : button(playing ? 'PAUSE' : 'PLAY_ARROW', playing ? 'Pause' : 'Play', () => player.toggle(), { size, className: 'play' }));
    const next = () => button('SKIP_NEXT', 'Next', () => player.next(), { disabled: !player.hasNext });

    // Stopping a click before it reaches the window would leave the folded controls open, hence closest()
    return html`<section class="bar" aria-label="Player" @contextmenu=${(e: MouseEvent) => popups.contextMenu(e, current.menu)}
      @click=${(e: MouseEvent) => { if (!(e.target as Element).closest('.icon-button, .extras, ytm-menu, ytm-seek, a')) togglePlayerPage(); }}>
      <ytm-seek preview></ytm-seek>
      <div class="left">
        ${button('SKIP_PREVIOUS', 'Previous', () => player.previous())}
        ${play(40)}
        ${next()}
        <ytm-clock></ytm-clock>
      </div>
      <div class="middle">
        <div class="art"><img src=${thumbUrl(current.thumbnail.thumbnails, 100) ?? ''} alt=""></div>
        <div class="text"><div class="title clip">${plain(current.title)}</div><div class="muted clip">${renderText(current.longBylineText)}</div></div>
        <div class="buttons">
          ${rating ? html`<div class="rate">${thumb('LIKE', 'Like')}${thumb('DISLIKE', 'Dislike')}</div>` : nothing}
          ${renderNode(current.menu)}
        </div>
      </div>
      <div class="right">
        <div class="extras ${this.expanded ? 'expanded' : ''}" @contextmenu=${own}>
          <input type="range" min="0" max="100" aria-label="Volume" style="--level:${muted ? 0 : volume}%" .value=${String(muted ? 0 : volume)} @input=${(e: Event) => player.setVolume(Number((e.target as HTMLInputElement).value))}>
          ${button(muted || !volume ? 'VOLUME_OFF' : 'VOLUME_UP', muted ? 'Unmute' : 'Mute', () => player.setVolume(volume, !muted))}
          ${button(repeat === 'ONE' ? 'REPEAT_ONE' : 'REPEAT', REPEAT_LABELS[repeat], () => player.cycleRepeat(), { className: repeat === 'NONE' ? '' : 'on' })}
          ${button('MUSIC_SHUFFLE', 'Shuffle', () => player.shuffle())}
        </div>
        <button type="button" class="icon-button expand" aria-label="Show volume, repeat and shuffle" aria-expanded=${this.expanded ? 'true' : 'false'}
          @click=${(e: Event) => { own(e); this.expanded = true; }}>${icon('ARROW_DROP_DOWN')}</button>
        <button type="button" class="icon-button toggle" aria-label="${open ? 'Close' : 'Open'} player page" title="${open ? 'Close' : 'Open'} player page"
          aria-expanded=${open ? 'true' : 'false'} @click=${togglePlayerPage}>${icon('ARROW_DROP_DOWN')}</button>
      </div>
      <div class="phone">${play(28)}${next()}</div>
    </section>`;
  }
}
customElements.define('ytm-player-bar', PlayerBar);
