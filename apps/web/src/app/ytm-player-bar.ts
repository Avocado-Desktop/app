import { LitElement, css, html, nothing } from 'lit';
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
import './ytm-controls.ts';

class PlayerBar extends LitElement {
  constructor() {
    super();
    new StoreController(this, player);
    new StoreController(this, library);
    new StoreController(this, router);
  }
  static override styles = [shared, css`
    .bar {
      position: fixed; z-index: 4; inset: auto 0 var(--pivot-h); height: var(--player-h); display: grid; grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
      align-items: center; gap: 24px; padding: 0 16px; background: var(--bar); cursor: pointer; animation: rise 0.3s var(--ease);
    }
    @keyframes rise { from { transform: translateY(100%); } }
    ytm-seek { position: absolute; inset: -8px 0 auto; }
    .track { display: flex; align-items: center; gap: 16px; min-width: 0; }
    .art { flex: none; height: 48px; border-radius: 2px; overflow: hidden; }
    .art img { display: block; height: 48px; min-width: 48px; max-width: 86px; object-fit: cover; }
    .text { min-width: 0; font-size: 14px; display: grid; gap: 6px; }
    .side { display: flex; justify-content: end; align-items: center; gap: 8px; font-size: 14px; }
    ytm-clock { margin-right: 16px; color: var(--muted); font-variant-numeric: tabular-nums; white-space: nowrap; }
    .rate { display: flex; align-items: center; height: 32px; border-radius: 16px; background: var(--fill); overflow: hidden; }
    .rate button { display: grid; place-items: center; width: 44px; height: 32px; }
    .rate button:hover { background: var(--fill-strong); }
    .rate button + button { border-left: 1px solid var(--fill-strong); }
    .round { width: 32px; height: 32px; background: var(--fill); }
    .volume { position: relative; display: flex; align-items: center; }
    .volume input { width: 0; opacity: 0; margin: 0; accent-color: #fff; transition: width 0.15s var(--ease), opacity 0.15s; cursor: pointer; }
    .volume:hover input, .volume:focus-within input { width: 84px; opacity: 1; margin-right: 10px; }
    ytm-menu { --menu-size: 32px; --menu-bg: var(--fill); }
    .phone { display: none; }
    @media (max-width: 935px) { ytm-clock, .volume { display: none; } .bar { gap: 12px; } }
    @media (max-width: 615px) {
      .bar { grid-template-columns: minmax(0, 1fr) auto; padding: 0 8px; }
      .wide { display: none; }
      .phone { display: flex; }
      .art, .art img { height: 44px; min-width: 44px; }
      ytm-seek { pointer-events: none; }
    }
  `];
  override render() {
    const { current, volume, muted, playing } = player;
    if (!current) return nothing;
    const rating = likeButtonForItem(current);
    const status = rating && library.status(rating);
    const own = (e: Event) => e.stopPropagation();
    const thumb = (wanted: 'LIKE' | 'DISLIKE', label: string) => html`<button type="button" aria-label=${label} title=${label} aria-pressed=${status === wanted ? 'true' : 'false'}
      @click=${() => press(rating!, wanted)}>${icon(status === wanted ? `${wanted}_ON` : wanted, 20)}</button>`;
    return html`<section class="bar" aria-label="Player" @click=${togglePlayerPage} @contextmenu=${(e: MouseEvent) => popups.contextMenu(e, current.menu)}>
      <ytm-seek></ytm-seek>
      <div class="track">
        <button type="button" class="art" aria-label="${router.watching ? 'Close' : 'Open'} player page" aria-expanded=${router.watching ? 'true' : 'false'}
          @click=${(e: Event) => { own(e); togglePlayerPage(); }}><img src=${thumbUrl(current.thumbnail.thumbnails, 100) ?? ''} alt=""></button>
        <div class="text"><div class="clip">${plain(current.title)}</div><div class="muted clip">${renderText(current.longBylineText)}</div></div>
      </div>
      <ytm-transport class="wide"></ytm-transport>
      <div class="side wide" @click=${own}>
        <ytm-clock></ytm-clock>
        ${rating ? html`<div class="rate">${thumb('LIKE', 'Like')}${thumb('DISLIKE', 'Dislike')}</div>` : nothing}
        <div class="volume">
          <input type="range" min="0" max="100" aria-label="Volume" .value=${String(muted ? 0 : volume)} @input=${(e: Event) => player.setVolume(Number((e.target as HTMLInputElement).value))}>
          <button type="button" class="icon-button round" aria-label=${muted ? 'Unmute' : 'Mute'} title=${muted ? 'Unmute' : 'Mute'} @click=${() => player.setVolume(volume, !muted)}>${icon(muted || !volume ? 'VOLUME_OFF' : 'VOLUME_UP', 18)}</button>
        </div>
        ${renderNode(current.menu)}
      </div>
      <div class="phone" @click=${own}>
        <button type="button" class="icon-button" aria-label=${playing ? 'Pause' : 'Play'} @click=${() => player.toggle()}>${icon(playing ? 'PAUSE' : 'PLAY_ARROW', 28)}</button>
        <button type="button" class="icon-button" aria-label="Next" ?disabled=${!player.hasNext} @click=${() => player.next()}>${icon('SKIP_NEXT')}</button>
      </div>
    </section>`;
  }
}
customElements.define('ytm-player-bar', PlayerBar);
