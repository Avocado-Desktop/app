# Relay: server-driven UI, YouTube Music style

An experiment recreating how music.youtube.com works: the server describes the page as a tree of
`*Renderer` objects, and the frontend draws whatever arrives. A [Hono](https://hono.dev) API answers in the
InnerTube response format; a [Lit](https://lit.dev) app renders it.

```sh
pnpm install
pnpm dev        # API on :8787, app on http://localhost:5173
pnpm test       # API tests, including parsing every page with YouTube.js
pnpm typecheck
pnpm capture    # record real responses for fixtures mode (optional: pnpm capture <search query>)
```

## How it fits together

| Step | Where |
|---|---|
| A URL maps to a request (`browse`, `search`) | `apps/web/src/router.ts` |
| The API builds a renderer tree | `apps/server/src/pages/`, using `src/build/` |
| Each renderer key maps to a custom element | `apps/web/src/registry.ts`, elements in `src/renderers/` |
| Clicks run the `*Endpoint` object the server attached | `apps/web/src/endpoints.ts` |
| Scrolling posts the server's continuation token | `ytm-section-list` in `src/renderers/shelves.ts` |
| Play posts `next`, which returns the queue | `apps/web/src/player-store.ts` |

To see the point of it, reorder the shelves in `apps/server/src/pages/home.ts` and reload. To support a new
renderer, add its type to `packages/innertube-types` and `register()` an element for it. Until then it shows
up as a dashed box naming the missing key.

## Data sources

The switch in the top bar sends an `x-source` header (`SOURCE=fixtures` changes the server's default).

- **Catalog**: an invented library in `apps/server/src/catalog/seed.ts`, with generated cover art.
- **Fixtures**: real logged-out responses recorded by `pnpm capture` through [YouTube.js](https://ytjs.dev).
  They are YouTube's content, so `apps/server/fixtures/*.json` is gitignored. Only the recorded pages exist;
  anything else answers with a "Not captured" message. Images load from Google's servers.

## Limits

Playback is a clock, with no audio. Overflow menus, likes, library and sign-in are not implemented.
