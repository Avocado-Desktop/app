import { defineConfig } from 'vite';

const api = process.env.API_URL ?? 'http://127.0.0.1:8787';
export default defineConfig({
  server: { proxy: { '/youtubei': api, '/img': api, '/videoplayback': api } },
});
