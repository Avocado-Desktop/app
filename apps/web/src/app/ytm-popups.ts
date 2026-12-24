import { LitElement, css, html, nothing, type PropertyValues } from 'lit';
import { query, state } from 'lit/decorators.js';
import type { Endpoint, PlaylistOption, RendererNode } from '@sdui/innertube-types';
import { post } from '../api.ts';
import { dispatch } from '../endpoints.ts';
import { hasIcon, icon } from '../icons.ts';
import { library } from '../library-store.ts';
import { player } from '../player-store.ts';
import { popups, type Dialog } from '../popups.ts';
import { renderNode } from '../registry.ts';
import { router } from '../router.ts';
import { GO_SHORTCUTS, SHORTCUTS } from '../shortcuts.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText } from '../text.ts';
import { toast } from '../toast.ts';

interface Entry { label: string; icon?: string; endpoint: Endpoint | undefined }
/** Flattens the menu item renderers into one shape. */
function entryOf(node: RendererNode): Entry[] {
  if ('menuNavigationItemRenderer' in node) {
    const { text, icon: glyph, navigationEndpoint } = node.menuNavigationItemRenderer;
    return [{ label: plain(text), icon: glyph?.iconType, endpoint: navigationEndpoint }];
  }
  if ('menuServiceItemRenderer' in node) {
    const { text, icon: glyph, serviceEndpoint } = node.menuServiceItemRenderer;
    return [{ label: plain(text), icon: glyph?.iconType, endpoint: serviceEndpoint }];
  }
  if ('menuServiceItemDownloadRenderer' in node) return [{ label: 'Download', icon: 'OFFLINE_DOWNLOAD', endpoint: node.menuServiceItemDownloadRenderer.serviceEndpoint }];
  if ('toggleMenuServiceItemRenderer' in node) {
    const t = node.toggleMenuServiceItemRenderer;
    const rated = library.rating(t.defaultServiceEndpoint?.likeEndpoint?.target.videoId);
    const on = rated ? rated === 'LIKE' : !!t.isToggled;
    return [{ label: plain(on ? t.toggledText : t.defaultText), icon: (on ? t.toggledIcon : t.defaultIcon)?.iconType, endpoint: on ? t.toggledServiceEndpoint : t.defaultServiceEndpoint }];
  }
  return [];
}

class PopupMenu extends LitElement {
  constructor() {
    super();
    new StoreController(this, popups);
  }
  static override styles = [shared, css`
    .shade { position: fixed; inset: 0; z-index: 20; }
    [role=menu] { position: fixed; z-index: 21; min-width: 242px; max-width: 320px; max-height: calc(100vh - 16px); overflow-y: auto; padding: 16px 0; background: var(--menu); border: 1px solid var(--line); border-radius: 2px; }
    button { display: flex; align-items: center; gap: 16px; width: 100%; height: 48px; padding: 0 16px; font-size: 14px; }
    button:hover, button:focus-visible { background: var(--fill); outline: 0; border-radius: 0; }
    @media (max-height: 640px) { button { height: 40px; } }
  `];
  override connectedCallback() {
    super.connectedCallback();
    addEventListener('resize', this.dismiss);
  }
  override disconnectedCallback() {
    super.disconnectedCallback();
    removeEventListener('resize', this.dismiss);
  }
  private dismiss = () => popups.closeMenu();
  override updated() {
    const menu = this.renderRoot.querySelector<HTMLElement>('[role=menu]');
    const request = popups.menu;
    if (!menu || !request) return;
    // Buttons hang the menu from their right edge; a right-click grows it from the pointer
    const { offsetWidth: w, offsetHeight: h } = menu;
    const left = request.anchorTop === undefined ? request.x : request.x - w;
    const top = request.y + h <= innerHeight - 8 ? request.y : (request.anchorTop ?? request.y) - h;
    menu.style.left = `${Math.max(8, Math.min(left, innerWidth - w - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(top, innerHeight - h - 8))}px`;
    menu.querySelector('button')?.focus({ preventScroll: true });
  }
  private onKeydown(event: KeyboardEvent) {
    const buttons = [...this.renderRoot.querySelectorAll<HTMLButtonElement>('[role=menuitem]')];
    const at = buttons.indexOf((this.renderRoot as ShadowRoot).activeElement as HTMLButtonElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: buttons.length - 1 }[event.key];
    if (to !== undefined) buttons.at(to % buttons.length)?.focus();
    else if (event.key === 'Escape' || event.key === 'Tab') popups.closeMenu(true);
    else return;
    event.preventDefault();
    event.stopPropagation();
  }
  override render() {
    const request = popups.menu;
    if (!request) return nothing;
    const item = player.queue.find((i) => i.menu?.menuRenderer === request.menu);
    const choose = (entry: Entry) => { popups.closeMenu(true); dispatch(entry.endpoint, item); };
    return html`<div class="shade" @click=${this.dismiss} @contextmenu=${(e: Event) => { e.preventDefault(); this.dismiss(); }}></div>
      <div role="menu" aria-label="Action menu" @keydown=${this.onKeydown}>${request.menu.items?.flatMap(entryOf).map((entry) => html`
        <button type="button" role="menuitem" @click=${() => choose(entry)}>${hasIcon(entry.icon) ? icon(entry.icon, 20) : html`<span style="width:20px"></span>`}${entry.label}</button>`)}</div>`;
  }
}
customElements.define('ytm-popup-menu', PopupMenu);

const plural = (n: number) => (n === 1 ? 'song' : 'songs');

class Dialogs extends LitElement {
  @query('dialog') private dialog!: HTMLDialogElement;
  @state() private options: PlaylistOption[] | undefined;
  @state() private link = '';
  @state() private details: { title: string; description: string } | undefined;
  private shown: Dialog | undefined;

  constructor() {
    super();
    new StoreController(this, popups);
  }
  static override styles = [shared, css`
    dialog { width: min(480px, calc(100vw - 32px)); max-height: min(80vh, 720px); padding: 24px; border: 1px solid var(--line); border-radius: 8px; background: var(--bar); color: var(--text); overflow-y: auto; }
    dialog::backdrop { background: rgb(0 0 0 / 0.6); }
    h2 { font-size: 24px; margin-bottom: 16px; }
    p { line-height: 1.5; }
    .body { white-space: pre-wrap; font-size: 14px; }
    .actions { display: flex; justify-content: end; gap: 8px; margin-top: 24px; }
    label { display: grid; gap: 8px; margin-top: 16px; font-size: 14px; color: var(--muted); }
    input, textarea { width: 100%; padding: 12px; border: 1px solid var(--fill-strong); border-radius: 4px; background: var(--fill); color: var(--text); font-size: 16px; resize: vertical; }
    .options { margin: 0 -24px; max-height: 320px; overflow-y: auto; }
    .option { display: flex; align-items: center; gap: 16px; width: 100%; padding: 8px 24px; }
    .option:hover { background: var(--fill); }
    .option img { width: 48px; height: 48px; border-radius: 2px; }
    .option span { flex: 1; min-width: 0; display: grid; gap: 4px; }
    dl { display: grid; grid-template-columns: auto 1fr; gap: 12px 24px; margin: 0; font-size: 14px; }
    dt { justify-self: start; } dd { margin: 0; color: var(--muted); }
    kbd { font: inherit; font-weight: 500; }
  `];
  override willUpdate() {
    const next = popups.dialog;
    if (next === this.shown) return;
    this.shown = next;
    this.options = undefined;
    this.link = '';
    this.details = undefined;
    if (next) void this.prepare(next);
  }
  override updated(_: PropertyValues<this>) {
    if (popups.dialog && !this.dialog.open) this.dialog.showModal();
    else if (!popups.dialog && this.dialog.open) this.dialog.close();
  }
  /** Fetches what a dialog shows, and closes it when that fails. */
  private async prepare(dialog: Dialog) {
    try {
      if (dialog.kind === 'share') {
        const { actions } = await post('share/get_share_panel', { serializedSharedEntity: dialog.entity });
        if (this.shown !== dialog) return;
        this.link = actions[0]?.openPopupAction.popup.unifiedSharePanelRenderer.contents[0]?.thirdPartyNetworkSection.copyLinkContainer.copyLinkRenderer.shortUrl ?? '';
      } else if (dialog.kind === 'add') {
        const { contents } = await post('playlist/get_add_to_playlist', dialog.videoIds.length === 1 ? { videoId: dialog.videoIds[0] } : {});
        if (this.shown === dialog) this.options = contents[0]?.addToPlaylistRenderer.playlists ?? [];
      } else if (dialog.kind === 'edit') {
        const { contents } = await post('browse', { browseId: `VL${dialog.playlistId}` });
        const root = contents && 'twoColumnBrowseResultsRenderer' in contents ? contents.twoColumnBrowseResultsRenderer.tabs[0]?.tabRenderer.content : undefined;
        const first = root && 'sectionListRenderer' in root ? root.sectionListRenderer.contents?.[0] : undefined;
        const header = first && 'musicResponsiveHeaderRenderer' in first ? first.musicResponsiveHeaderRenderer : undefined;
        if (this.shown === dialog) this.details = { title: plain(header?.title), description: plain(header?.description?.musicDescriptionShelfRenderer.description) };
      }
    } catch (error) {
      if (this.shown !== dialog) return;
      popups.closeDialog();
      toast(error instanceof Error ? error.message : 'That didn’t work.');
    }
  }
  private async submit(event: SubmitEvent, dialog: Extract<Dialog, { kind: 'create' | 'edit' }>) {
    event.preventDefault();
    const form = new FormData(event.target as HTMLFormElement);
    const title = String(form.get('title')).trim();
    const description = String(form.get('description')).trim();
    if (!title) return;
    popups.closeDialog();
    if (dialog.kind === 'create') {
      const created = await library.write(() => post('playlist/create', { title, description, videoIds: dialog.videoIds }), dialog.videoIds.length ? `Saved to ${title}` : 'Playlist created');
      if (created && !dialog.videoIds.length) router.navigate(`/playlist?list=${created.playlistId}`);
    } else {
      await library.write(() => post('browse/edit_playlist', { playlistId: dialog.playlistId, actions: [
        { action: 'ACTION_SET_PLAYLIST_NAME', playlistName: title }, { action: 'ACTION_SET_PLAYLIST_DESCRIPTION', playlistDescription: description },
      ] }), 'Playlist updated');
    }
  }
  private add(playlistId: string, title: string, videoIds: string[]) {
    popups.closeDialog();
    void library.write(() => post('browse/edit_playlist', { playlistId, actions: videoIds.map((addedVideoId) => ({ action: 'ACTION_ADD_VIDEO' as const, addedVideoId })) }), `Saved to ${title}`);
  }
  private async deletePlaylist(playlistId: string) {
    popups.closeDialog();
    // Leave the playlist's own page first, so it isn't refetched once gone
    if (new URLSearchParams(router.page.split('?')[1]).get('list') === playlistId) router.navigate('/library');
    await library.write(() => post('playlist/delete', { playlistId }), 'Playlist deleted');
  }
  private async copy() {
    try {
      await navigator.clipboard.writeText(this.link);
      toast('Link copied');
      popups.closeDialog();
    } catch {
      this.renderRoot.querySelector<HTMLInputElement>('.share')?.select();
      toast('Copying was blocked. The link is selected, so you can copy it yourself.');
    }
  }

  private body(d: Dialog) {
    const close = (label: string, className = 'pill text') => html`<button type="button" class=${className} @click=${() => popups.closeDialog()}>${label}</button>`;
    switch (d.kind) {
      case 'text': return html`<h2>${d.title}</h2><p class="body">${renderText(d.body)}</p><div class="actions">${close('Close')}</div>`;
      case 'prompt': return html`<h2>${renderText(d.title)}</h2><p>${renderText(d.content)}</p>
        <div class="actions">${close('Not now')}<span @click=${() => popups.closeDialog()}>${renderNode(d.button)}</span></div>`;
      case 'share': return html`<h2>Share</h2><input class="share" readonly aria-label="Link" .value=${this.link}>
        <div class="actions">${close('Close')}<button type="button" class="pill solid" ?disabled=${!this.link} @click=${this.copy}>Copy</button></div>`;
      case 'add': return html`<h2>Save to playlist</h2>
        ${d.videoIds.length > 1 ? html`<p class="muted">${d.videoIds.length} ${plural(d.videoIds.length)}</p>` : nothing}
        ${this.options?.length === 0 ? html`<p class="muted">You have no playlists yet.</p>` : nothing}
        <div class="options">${this.options?.map(({ playlistAddToOptionRenderer: o }) => html`<button type="button" class="option" @click=${() => this.add(o.playlistId, plain(o.title), d.videoIds)}>
          <img src=${o.thumbnail?.thumbnails[0]?.url ?? ''} alt=""><span><div class="clip">${plain(o.title)}</div><div class="clip muted">${plain(o.shortBylineText)}</div></span>
          ${o.containsSelectedVideos === 'ALL' ? icon('CHECK', 20) : nothing}</button>`)}</div>
        <div class="actions">${close('Cancel')}<button type="button" class="pill solid" @click=${() => popups.open({ kind: 'create', videoIds: d.videoIds })}>${icon('ADD', 20)}New playlist</button></div>`;
      case 'create': case 'edit': {
        if (d.kind === 'edit' && !this.details) return html`<div class="spinner"></div>`;
        return html`<form @submit=${(e: SubmitEvent) => this.submit(e, d)}><h2>${d.kind === 'edit' ? 'Edit playlist' : 'New playlist'}</h2>
          <label>Title<input name="title" required maxlength="150" autocomplete="off" autofocus .value=${this.details?.title ?? ''}></label>
          <label>Description<textarea name="description" rows="3" maxlength="1000" .value=${this.details?.description ?? ''}></textarea></label>
          <div class="actions">${close('Cancel')}<button class="pill solid">${d.kind === 'edit' ? 'Save' : 'Create'}</button></div></form>`;
      }
      case 'delete': return html`<h2>Delete playlist</h2><p>This removes the playlist for good. The songs in it stay in the catalog.</p>
        <div class="actions">${close('Cancel')}<button type="button" class="pill solid" @click=${() => this.deletePlaylist(d.playlistId)}>Delete</button></div>`;
      case 'shortcuts': return html`<h2>Keyboard shortcuts</h2>
        <dl>${[...SHORTCUTS.map(([keys, does]) => [keys, does]), ...GO_SHORTCUTS, ['Alt+↑ or ↓', 'Move the focused song in the queue']].map(([keys, does]) => html`<dt><kbd>${keys}</kbd></dt><dd>${does}</dd>`)}</dl>
        <div class="actions">${close('Close')}</div>`;
    }
  }
  override render() {
    return html`<dialog @close=${() => { if (popups.dialog) popups.closeDialog(); }} @click=${(e: Event) => { if (e.target === this.dialog) popups.closeDialog(); }}>
      ${popups.dialog ? this.body(popups.dialog) : nothing}</dialog>`;
  }
}
customElements.define('ytm-dialogs', Dialogs);
