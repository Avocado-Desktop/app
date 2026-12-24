import type { Node, RendererMap, Text } from '@sdui/innertube-types';

export type Dialog =
  | { kind: 'prompt'; title?: Text; content?: Text; button?: Node<'buttonRenderer'> }
  | { kind: 'text'; title: string; body: Text }
  | { kind: 'share'; entity: string }
  | { kind: 'add'; videoIds: string[] }
  | { kind: 'create'; videoIds: string[] }
  | { kind: 'edit'; playlistId: string }
  | { kind: 'delete'; playlistId: string }
  | { kind: 'shortcuts' };

export interface MenuRequest {
  menu: RendererMap['menuRenderer'];
  /** Viewport point. A menu without room there flips to end at `anchorRight` or above `anchorTop`. */
  x: number; y: number; anchorTop?: number; anchorRight?: number;
}

/** What floats above the page. One menu and one dialog at a time. */
class Popups extends EventTarget {
  menu: MenuRequest | undefined;
  dialog: Dialog | undefined;
  #returnTo: HTMLElement | undefined;

  openMenu(request: MenuRequest, returnTo?: HTMLElement) {
    this.menu = request;
    this.#returnTo = returnTo;
    this.#changed();
  }
  /** Opens the menu of a row or card where it was right-clicked. */
  contextMenu(event: MouseEvent, node: Node<'menuRenderer'> | undefined) {
    if (!node?.menuRenderer.items?.length || event.shiftKey) return;
    event.preventDefault();
    event.stopPropagation();
    this.openMenu({ menu: node.menuRenderer, x: event.clientX, y: event.clientY });
  }
  closeMenu(restoreFocus = false) {
    if (!this.menu) return;
    this.menu = undefined;
    if (restoreFocus) this.#returnTo?.focus();
    this.#changed();
  }
  open(dialog: Dialog) {
    this.menu = undefined;
    this.dialog = dialog;
    this.#changed();
  }
  closeDialog() {
    this.dialog = undefined;
    this.#changed();
  }
  #changed() { this.dispatchEvent(new Event('change')); }
}
export const popups = new Popups();
