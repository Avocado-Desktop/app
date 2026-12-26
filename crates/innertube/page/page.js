import "./basics.js";
import { JSDOM } from "jsdom";

const url = "https://www.youtube.com/";
const { window } = new JSDOM("<!DOCTYPE html><html><head></head><body></body></html>", { url, referrer: url });
// The script finds everything of a page on the global object, as it would in a browser. The language's own stay.
for (const name of Object.getOwnPropertyNames(window)) {
  if (name in globalThis) continue;
  const value = window[name];
  // Functions of a window want to be called on it
  const own = typeof value === "function" && !/^[A-Z]/.test(name);
  Object.defineProperty(globalThis, name, { value: own ? value.bind(window) : value, writable: true, configurable: true });
}
globalThis.window = globalThis.self = globalThis;

let signals;
let mint;
/** Runs BotGuard's program, and resolves to what Google wants to see for it. */
globalThis.runBotGuard = async (interpreter, program, name) => {
  (0, eval)(interpreter);
  signals = [];
  const snapshot = await new Promise((resolve, reject) => {
    Promise.resolve(globalThis[name].a(program, resolve, true, undefined, () => {}, [[], []], undefined, false, Array(5).fill(() => {}))).catch(reject);
  });
  return await new Promise((resolve) => snapshot(resolve, [undefined, undefined, signals, undefined]));
};
/** Takes the integrity token that Google gave for it, as bytes. */
globalThis.receiveIntegrity = async (token) => {
  if (typeof signals?.[0] !== "function") throw new Error("BotGuard was not satisfied");
  mint = await signals[0](Uint8Array.from(token));
};
globalThis.userAgent = () => navigator.userAgent;
globalThis.mintToken = async (binding) => [...(await mint(new TextEncoder().encode(binding)))];
