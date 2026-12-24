import type { ReactiveController, ReactiveControllerHost } from 'lit';

/** Re-renders the host whenever the store fires `change`. */
export class StoreController implements ReactiveController {
  #host; #store;
  constructor(host: ReactiveControllerHost, store: EventTarget) {
    this.#host = host;
    this.#store = store;
    host.addController(this);
  }
  #update = () => this.#host.requestUpdate();
  hostConnected() { this.#store.addEventListener('change', this.#update); }
  hostDisconnected() { this.#store.removeEventListener('change', this.#update); }
}
