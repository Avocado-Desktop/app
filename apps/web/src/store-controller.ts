import type { ReactiveController, ReactiveControllerHost } from 'lit';

/** Re-renders the host whenever the store fires one of the events. */
export class StoreController implements ReactiveController {
  #host; #store; #events;
  constructor(host: ReactiveControllerHost, store: EventTarget, ...events: string[]) {
    this.#events = events.length ? events : ['change'];
    this.#host = host;
    this.#store = store;
    host.addController(this);
  }
  #update = () => this.#host.requestUpdate();
  hostConnected() { for (const e of this.#events) this.#store.addEventListener(e, this.#update); }
  hostDisconnected() { for (const e of this.#events) this.#store.removeEventListener(e, this.#update); }
}
