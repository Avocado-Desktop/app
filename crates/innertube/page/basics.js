// What jsdom takes for granted from its host, and a bare engine lacks
const provide = (name, value) => { if (!(name in globalThis)) Object.defineProperty(globalThis, name, { value, writable: true, configurable: true }); };
provide("self", globalThis);
provide("TextEncoder", class TextEncoder {
  get encoding() { return "utf-8"; }
  encode(text = "") {
    const bytes = [];
    for (const character of String(text)) {
      let code = character.codePointAt(0);
      if (code >= 0xd800 && code <= 0xdfff) code = 0xfffd;
      if (code < 0x80) bytes.push(code);
      else if (code < 0x800) bytes.push(0xc0 | (code >> 6), 0x80 | (code & 63));
      else if (code < 0x10000) bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
      else bytes.push(0xf0 | (code >> 18), 0x80 | ((code >> 12) & 63), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
    }
    return new Uint8Array(bytes);
  }
});
provide("TextDecoder", class TextDecoder {
  constructor(encoding = "utf-8") {
    this.encoding = String(encoding).toLowerCase();
  }
  decode(bytes = new Uint8Array()) {
    bytes = new Uint8Array(bytes.buffer ?? bytes, bytes.byteOffset ?? 0, bytes.byteLength);
    if (this.encoding === "latin1") return Array.from(bytes, (byte) => String.fromCharCode(byte)).join("");
    if (!["utf-8", "utf8"].includes(this.encoding)) throw new RangeError(`${this.encoding} can't be decoded here`);
    let escaped = "";
    for (const byte of bytes) escaped += "%" + byte.toString(16).padStart(2, "0");
    return decodeURIComponent(escaped);
  }
});
const started = Date.now();
provide("performance", { timeOrigin: started, now: () => Date.now() - started });
provide("process", { version: "v24.0.0", versions: {}, platform: "linux", arch: "none", env: {}, cwd: () => "/" });
provide("AbortController", class AbortController { signal = { aborted: false, addEventListener() {}, removeEventListener() {} }; abort() { this.signal.aborted = true; } });
const { createTimer, cancelTimer } = Deno.core;
provide("setTimeout", (task, delay = 0, ...values) => createTimer(() => task(...values), Number(delay) || 0, undefined, false, true));
provide("clearTimeout", (timer) => { if (timer) cancelTimer(timer); });
provide("setImmediate", (task, ...values) => setTimeout(task, 0, ...values));
const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
provide("btoa", (text) => {
  text = String(text);
  let result = "";
  for (let at = 0; at < text.length; at += 3) {
    const [a, b, c] = [0, 1, 2].map((offset) => text.charCodeAt(at + offset));
    if (a > 255 || b > 255 || c > 255) throw new Error("not bytes");
    const bits = (a << 16) | ((b || 0) << 8) | (c || 0);
    for (let i = 0; i < 4; i++) result += at + i > text.length ? "=" : alphabet[(bits >> (18 - 6 * i)) & 63];
  }
  return result;
});
provide("atob", (text) => {
  text = String(text).replace(/[\t\n\f\r ]/g, "");
  if (text.length % 4 === 0) text = text.replace(/==?$/, "");
  if (text.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(text)) throw new Error("not base64");
  let result = "", bits = 0, count = 0;
  for (const character of text) {
    bits = ((bits << 6) | alphabet.indexOf(character)) & 0xffff;
    count += 6;
    if (count >= 8) result += String.fromCharCode((bits >> (count -= 8)) & 255);
  }
  return result;
});
