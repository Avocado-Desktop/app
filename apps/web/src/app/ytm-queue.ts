import { LitElement, css, html } from 'lit';
import { icon } from '../icons.ts';
import { player } from '../player-store.ts';
import { renderNode } from '../registry.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain } from '../text.ts';

class Queue extends LitElement {
  constructor() {
    super();
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    :host { position: fixed; z-index: 3; top: var(--nav-h); right: 0; bottom: var(--player-h); width: min(100vw, 380px); display: flex; flex-direction: column; background: var(--surface); border-left: 1px solid var(--line); }
    header { display: flex; align-items: center; padding: 14px 12px 14px 16px; }
    header div { flex: 1; min-width: 0; }
    h2 { font-size: 18px; }
    .small { font-size: 14px; }
    .items { overflow-y: auto; padding-bottom: 12px; }
  `];
  override render() {
    return html`
      <header><div><div class="small muted">${plain(player.header?.title) || 'Playing from'}</div><h2 class="clip">${plain(player.header?.subtitle) || 'Queue'}</h2></div>
        <button type="button" class="icon-button" aria-label="Close queue" @click=${() => this.dispatchEvent(new Event('close'))}>${icon('CLOSE')}</button></header>
      <div class="items">${player.queue.map((item) => renderNode({ playlistPanelVideoRenderer: item }))}</div>`;
  }
}
customElements.define('ytm-queue', Queue);
