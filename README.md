# Avocado: server-driven UI, YouTube Music style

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
| Play posts `next`, which returns the queue and the player tabs | `apps/web/src/player-store.ts` |
| Lyrics and Related are `browse` pages named by those tabs | `apps/web/src/app/ytm-player-page.ts` |
| ⋮ menus arrive with each item, as endpoints | `apps/server/src/build/menus.ts` |

To see the point of it, reorder the shelves in `apps/server/src/pages/home.ts` and reload. To support a new
renderer, add its type to `packages/innertube-types` and `register()` an element for it. Until then it shows
up as a dashed box naming the missing key.

## Data sources

The ⋮ menu in the top bar switches between three sources. It sends an `x-source` header (`SOURCE=fixtures` or `SOURCE=live` changes the server's default).

- **Catalog**: an invented library in `apps/server/src/catalog/seed.ts`, with generated cover art and original
  lyrics. Likes, subscriptions and playlists are saved in `apps/server/data/library.json`; delete it to start over.
- **Fixtures**: real logged-out responses recorded by `pnpm capture` through [YouTube.js](https://ytjs.dev).
  An optional `apps/server/fixtures/account.json` in the same format adds signed-in pages, and wins where both have one.
  They are YouTube's content, so `apps/server/fixtures/*.json` is gitignored. Only the recorded pages exist;
  anything else answers with an error saying so, and anything that writes asks you to sign in. Images load from Google's servers.
- **Live**: the server forwards each request to the real API at `music.youtube.com/youtubei/v1` as the web client
  (`WEB_REMIX`, id 67), signed out and without cookies. The client version and visitor id are read from the site's
  `sw.js_data`, so they follow its releases. Anything that writes is refused before it leaves the server.

## Audio

Pressing play posts `player`, which answers with an audio address under `streamingData.adaptiveFormats`, as YouTube's does.
The page plays it with an `<audio>` element and turns loud songs down by `loudnessDb`.

- **Catalog**: `apps/server/src/audio/synth.ts` composes each song from its id and the artist's moods. Nothing is stored:
  any byte range of the WAV is rendered when asked for, which is what makes seeking work.
- **Fixtures and Live**: `apps/server/src/youtube-audio.ts` finds and deciphers the stream with YouTube.js. Signed out and
  without a proof-of-origin token, YouTube sends about the first minute of a song and refuses the rest, so that is what plays.

## Limits

- Real songs stop after about a minute (see Audio).
- No accounts, comments, downloads, podcasts or uploads.
- Layout and behaviour follow YouTube Music's web app; name, logo, accent colour and heading font are Avocado's own.

Press `?` in the app for keyboard shortcuts.
