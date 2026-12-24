import { css, html, nothing } from 'lit';
import { property } from 'lit/decorators.js';
import { icon } from '../icons.ts';
import { library } from '../library-store.ts';
import { popups } from '../popups.ts';
import { likeButtonOf, press } from '../ratings.ts';
import { Renderer, register } from '../registry.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';

/** The ⋮ button. With `ratings`, also the thumbs that rows show on hover. */
class Menu extends Renderer<'menuRenderer'> {
  @property({ type: Boolean }) ratings = false;
  @property() videoId: string | undefined;
  constructor() {
    super();
    new StoreController(this, library);
  }
  static override styles = [shared, css`
    :host { display: inline-flex; align-items: center; }
    .icon-button { width: var(--menu-size, 40px); height: var(--menu-size, 40px); background: var(--menu-bg, none); }
    .icon-button:hover { background: var(--menu-hover, var(--fill-strong)); }
    @media (hover: none) { .thumb { display: none; } }
  `];
  private open(event: MouseEvent) {
    event.stopPropagation();
    const button = event.currentTarget as HTMLElement;
    const box = button.getBoundingClientRect();
    popups.openMenu({ menu: this.data, x: box.left, y: box.bottom, anchorTop: box.top, anchorRight: box.right }, button);
  }
  private thumb(status: 'LIKE' | 'DISLIKE', label: string) {
    const rating = likeButtonOf({ menuRenderer: this.data }, this.videoId);
    if (!rating) return nothing;
    const on = library.status(rating) === status;
    return html`<button type="button" class="icon-button thumb" aria-label=${label} aria-pressed=${on ? 'true' : 'false'}
      @click=${(e: Event) => { e.stopPropagation(); press(rating, status); }}>${icon(on ? `${status}_ON` : status, 20)}</button>`;
  }
  override render() {
    return html`${this.ratings ? html`${this.thumb('DISLIKE', 'Dislike')}${this.thumb('LIKE', 'Like')}` : nothing}
      ${this.data.items?.length ? html`<button type="button" class="icon-button" aria-haspopup="menu" aria-label="Action menu" @click=${this.open}>${icon('MORE_VERT', 22)}</button>` : nothing}`;
  }
}
register('menuRenderer', 'ytm-menu', Menu);
