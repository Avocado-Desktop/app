// Bundles page.js with jsdom into the one script that src/youtube/proof.rs runs.
import { readFileSync, writeFileSync } from "node:fs";
import { isBuiltin } from "node:module";
import { gzipSync } from "node:zlib";
import { build } from "esbuild";

// Nothing of Node is there, and nothing of the network. What jsdom can't start without is replaced by the least that does.
const replacements = {
  // Without it a page has no way to load anything
  "undici": `class Dispatcher { compose() { return this; } }
module.exports = { Dispatcher, Agent: Dispatcher, interceptors: { decompress() {} }, getGlobalDispatcher: () => new Dispatcher() };`,
  // The parser is a stream, which gets the whole document at once
  "node:stream": `const EventEmitter = require("node:events");
class Writable extends EventEmitter {
  write(chunk, encoding, done = typeof encoding === "function" ? encoding : () => {}) { this._write(chunk, "utf8", done); return true; }
  end(chunk, encoding, done) {
    if (typeof chunk === "string") this.write(chunk);
    const last = [chunk, encoding, done].find((it) => typeof it === "function");
    const finish = () => { this.emit("finish"); last?.(); };
    if (this._final) this._final(finish); else finish();
    return this;
  }
  destroy() { return this; }
}
module.exports = { Writable, Readable: Writable, Transform: Writable, PassThrough: Writable, Stream: Writable };`,
  "node:os": "module.exports = { cpus: () => Array(8).fill({}), availableParallelism: () => 8 };",
  // The parser of styles copies strings with it
  "node:buffer": `class Copy { constructor(text = "") { this.text = text; } write(text) { this.text = text; } toString() { return this.text; } }
module.exports = { Buffer: { from: (text) => new Copy(text), allocUnsafeSlow: () => new Copy() } };`,
  "node:events": `class EventEmitter {
  listeners(name) { this.known ??= new Map(); if (!this.known.has(name)) this.known.set(name, []); return this.known.get(name); }
  on(name, listener) { this.listeners(name).push(listener); return this; }
  once(name, listener) { const run = (...values) => { this.off(name, run); listener.apply(this, values); }; return this.on(name, run); }
  off(name, listener) { this.known?.set(name, this.listeners(name).filter((it) => it !== listener)); return this; }
  emit(name, ...values) { const all = this.listeners(name); for (const listener of [...all]) listener.apply(this, values); return all.length > 0; }
}
EventEmitter.EventEmitter = EventEmitter; module.exports = EventEmitter;`,
};
/** Can be looked at, but not made or relied on. */
const nothing = (name) => `
const nothing = (name) => new Proxy(function () {}, {
  get: (target, key) => key === Symbol.toPrimitive ? () => name : key === "prototype" ? target.prototype : key === "__esModule" ? false : nothing(name + "." + String(key)),
  apply: () => undefined,
  construct: () => { throw new Error(name + " is not in this page"); },
});
module.exports = nothing(${JSON.stringify(name)});`;

const result = await build({
  entryPoints: ["page.js"], bundle: true, write: false, metafile: true, minify: true, legalComments: "none",
  format: "iife", platform: "browser", mainFields: ["main"],
  define: { "require.resolve": "String", global: "globalThis", __dirname: '"/"', __filename: '"/"', "process.env.NODE_ENV": '"production"' },
  plugins: [{
    name: "replacements",
    setup(build) {
      const absent = (path) => (isBuiltin(path) && !path.startsWith("punycode")) || /^(undici|canvas|@napi-rs\/canvas)(\/|$)/.test(path);
      build.onResolve({ filter: /.*/ }, ({ path }) => absent(path) ? { path, namespace: "replacements" } : undefined);
      build.onLoad({ filter: /.*/, namespace: "replacements" }, ({ path }) => ({ contents: replacements[path] ?? nothing(path), loader: "js" }));
    },
  }],
});
writeFileSync("page.min.js.gz", gzipSync(result.outputFiles[0].contents, { level: 9 }));

const isc = (author) => `Copyright (c) ${author}

Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted,
provided that the above copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.`;
const { inputs } = Object.values(result.metafile.outputs)[0];
const packages = new Set(Object.keys(inputs).flatMap((path) => path.match(/^.*node_modules\/(?:@[^/]+\/)?[^/]+/) ?? []));
const licenses = [...packages].sort().map((path) => {
  const { name, version, license, author } = JSON.parse(readFileSync(`${path}/package.json`));
  const file = ["LICENSE", "LICENSE.md", "LICENSE.txt", "license", "LICENSE-MIT.txt", "LICENCE", "LICENCE.md"].find((file) => {
    try { return readFileSync(`${path}/${file}`); } catch { return false; }
  });
  if (!file && license !== "ISC") throw new Error(`${name} comes without the text of its license, ${license}`);
  return `${name} ${version} (${license})\n\n${file ? readFileSync(`${path}/${file}`, "utf8").trim() : isc(author)}`;
});
writeFileSync("LICENSES.txt", licenses.join(`\n\n${"-".repeat(80)}\n\n`) + "\n");
