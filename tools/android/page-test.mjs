// The phone's browser's page script (android/app/src/main/assets/browser/page.js) in Node, against
// a fake bridge and a fake page: what it says to the bridge, what it takes from it, and what the
// add-on's video.js, run inside it, gets from its extension APIs. `node tools/android/page-test.mjs`
// (as tools/extension/test.mjs tests the add-on's logic against fake browser APIs).

import assert from "node:assert/strict";
import fs from "node:fs";
import vm from "node:vm";
import { webcrypto } from "node:crypto";

const source = fs.readFileSync(new URL("../../android/app/src/main/assets/browser/page.js", import.meta.url), "utf8");
const KEY = "k".repeat(64);
const MESSAGES = { video_download: { message: "Video herunterladen" }, video_sized: { message: "$1 ($2)" } };

// page.js as BrowserBridge.kt injects it, with a stand-in for video.js that hands out the API.
function load(href, { top = true, ancestors = [] } = {}) {
  const sent = [];
  let heard = null;
  let api = null;
  const listeners = {};
  class HTMLFormElement {}
  class FormData {
    constructor(form) {
      this.entries = form.fields;
    }
    [Symbol.iterator]() {
      return this.entries[Symbol.iterator]();
    }
  }
  const url = new URL(href);
  const dispatched = [];
  const winListeners = {};
  class PointerEvent {
    constructor(type, init) {
      Object.assign(this, init, { type });
    }
  }
  class HTMLVideoElement {}
  const ctx = {
    addEventListener: (type, f) => (winListeners[type] = f),
    dispatchEvent: (e) => dispatched.push(e),
    PointerEvent,
    HTMLVideoElement,
    setInterval,
    clearInterval,
    Date,
    location: { href, protocol: url.protocol, origin: url.origin, ancestorOrigins: ancestors },
    crypto: webcrypto,
    URL: class extends URL {},
    URLSearchParams,
    Blob,
    FormData,
    HTMLFormElement,
    navigator: { language: "de-DE" },
    document: { addEventListener: (type, f) => (listeners[type] = f) },
    setTimeout,
    btoa: (s) => Buffer.from(s, "binary").toString("base64"),
    JSON,
    Promise,
    Map,
    Array,
    Uint8Array,
    Number,
    String,
    Object,
    Boolean,
    __bridge: {
      postMessage: (s) => sent.push(JSON.parse(s)),
      addEventListener: (type, f) => (heard = f),
    },
    __take: (a) => (api = a),
  };
  ctx.window = ctx;
  ctx.window.top = top ? ctx : {};
  ctx.URL.createObjectURL = () => "blob:" + url.origin + "/1";
  ctx.URL.revokeObjectURL = () => {};
  const script = source
    .replaceAll("__MDM_BRIDGE__", "__bridge")
    .replace("__MDM_SECRET__", KEY)
    .replace("__MDM_MESSAGES__", JSON.stringify(MESSAGES))
    .replace("/*__MDM_VIDEO_JS__*/", "__take(globalThis.browser);");
  vm.createContext(ctx);
  vm.runInContext(script, ctx);
  const answer = (id, reply, secret = sent[0].page) => heard({ data: JSON.stringify({ secret, id, reply }) });
  const hear = (m) => heard({ data: JSON.stringify(m) });
  return { ctx, sent, api, answer, hear, listeners, winListeners, dispatched };
}

const tick = () => new Promise((r) => setImmediate(r));
// Objects made in the page's realm compared as data (their prototypes are the page's own).
const same = (a, b, m) => assert.deepEqual(JSON.parse(JSON.stringify(a ?? null)), JSON.parse(JSON.stringify(b ?? null)), m);

// It says hello first, with the key and a secret of its own, and takes the bridge's name away.
{
  const p = load("https://video.example/watch/1");
  assert.equal(p.sent.length, 1);
  assert.equal(p.sent[0].kind, "hello");
  assert.equal(p.sent[0].secret, KEY);
  assert.match(p.sent[0].page, /^[0-9a-f]{64}$/);
  assert.equal(p.sent[0].origin, "https://video.example");
  assert.equal("__bridge" in p.ctx, false, "the bridge's name is gone from the page");
  assert.equal(p.ctx.browser, undefined, "the page has no `browser` of video.js's");
}

// video.js's panel question, answered as the add-on's background answers it.
{
  const p = load("https://video.example/watch/1");
  const asked = p.api.runtime.sendMessage({ type: "panel" });
  await tick();
  const q = p.sent[1];
  assert.equal(q.kind, "native");
  assert.equal(q.secret, p.sent[0].page);
  same(q.msg, { panel: true, url: "https://video.example/watch/1" });
  // An answer with another secret is not taken.
  p.answer(q.id, { ok: false }, "not-the-secret");
  p.answer(q.id, { ok: true, compact: true, scale: 120, full: false });
  same(await asked, { on: true, compact: true, scale: 120 });
}

// A frame of another site's page: the tab's site goes as the referrer.
{
  const p = load("https://player.example/embed/7", { top: false, ancestors: ["https://blog.example"] });
  p.api.runtime.sendMessage({ type: "panel" });
  await tick();
  same(p.sent[1].msg, { panel: true, url: "https://player.example/embed/7", referrer: "https://blog.example/" });
}

// The quality menu's look-up: the video's own page on this site, its file, the cookies of both.
{
  const p = load("https://video.example/feed");
  const asked = p.api.runtime.sendMessage({ type: "video-lookup", url: "https://video.example/watch/9", src: "https://cdn.example/9.m3u8", title: "Nine" });
  await tick();
  const q = p.sent[1];
  same(q.msg, { videoLookup: { page: "https://video.example/watch/9", src: "https://cdn.example/9.m3u8" } });
  same(q.cookiesFor, ["https://video.example/watch/9", "https://cdn.example/9.m3u8"]);
  p.answer(q.id, { ok: true, lookup: { state: "pending", token: "t1" } });
  same(await asked, { lookup: { state: "pending", token: "t1" }, show: "https://cdn.example/9.m3u8", post: "https://video.example/watch/9" });
  // Another site's address is never the video's: the page is.
  p.api.runtime.sendMessage({ type: "video-lookup", url: "https://elsewhere.example/v", title: "T" });
  await tick();
  assert.equal(p.sent[2].msg.videoLookup.page, "https://video.example/feed");
  assert.equal(p.sent[2].msg.videoLookup.title, "T");
}

// YouTube: a page whose button names no watch address has no video to look up.
{
  const p = load("https://www.youtube.com/");
  same(await p.api.runtime.sendMessage({ type: "video-lookup", title: "Home" }), { ok: false, why: "unnamed" });
  assert.equal(p.sent.length, 1, "the app isn't asked");
}

// Questions with no token, and a choice that isn't a row, never reach the app.
{
  const p = load("https://video.example/watch/1");
  same(await p.api.runtime.sendMessage({ type: "video-poll", token: "" }), { lookup: { state: "gone" } });
  same(await p.api.runtime.sendMessage({ type: "video-pick", token: "t", choice: -1 }), { fallback: true });
  same(await p.api.runtime.sendMessage({ type: "get-mdm" }), { ok: false });
  same(await p.api.runtime.sendMessage({ type: "top-fullscreen", on: true }), { ok: false });
  assert.equal(p.sent.length, 1, "nothing but the hello went to the bridge");
}

// The click on a plain file: downloaded as a file, its address to show.
{
  const p = load("https://video.example/watch/1");
  const asked = p.api.runtime.sendMessage({ type: "video", url: "https://video.example/watch/1", src: "https://cdn.example/1.mp4", direct: true, title: "One" });
  await tick();
  same(p.sent[1].msg, { video: true, url: "https://video.example/watch/1", src: "https://cdn.example/1.mp4", direct: true, title: "One", referrer: "" });
  p.answer(p.sent[1].id, { ok: true });
  same(await asked, { ok: true, why: undefined, show: "https://cdn.example/1.mp4" });
}

// The add-on's words, in the language given, with their placeholders.
{
  const p = load("https://video.example/");
  assert.equal(p.api.i18n.getMessage("video_download"), "Video herunterladen");
  assert.equal(p.api.i18n.getMessage("video_sized", ["1080p", "412 MB"]), "1080p (412 MB)");
  assert.equal(p.api.i18n.getMessage("unknown"), "", "video.js falls back to its English");
  assert.equal(p.api.i18n.getUILanguage(), "de-DE");
  assert.ok(p.api.runtime.id);
  await p.api.storage.local.set({ positions: { a: 1 } });
  same(await p.api.storage.local.get({ positions: {}, other: 2 }), { positions: { a: 1 }, other: 2 });
}

// A form posted: its fields, for the download it may start; a GET form, nothing.
{
  const p = load("https://files.example/get");
  const form = Object.assign(new p.ctx.HTMLFormElement(), {
    method: "post",
    action: "/download",
    enctype: "application/x-www-form-urlencoded",
    fields: [["id", "42"], ["name", "a b"]],
  });
  p.listeners.submit({ target: form });
  same(p.sent[1], { secret: p.sent[0].page, kind: "form", origin: "https://files.example", url: "https://files.example/download", post: "id=42&name=a+b" });
  p.listeners.submit({ target: Object.assign(new p.ctx.HTMLFormElement(), { method: "get", fields: [] }) });
  assert.equal(p.sent.length, 2);
}

// A file the page made itself, read in parts when the bridge asks for it (with this page's secret).
{
  const p = load("https://files.example/");
  const url = p.ctx.URL.createObjectURL(new Blob(["hello, phone"], { type: "text/plain" }));
  p.hear({ secret: "wrong", blob: url, max: 1000 });
  await tick();
  assert.equal(p.sent.length, 1, "asked with another secret: nothing read");
  p.hear({ secret: p.sent[0].page, blob: url, max: 1000 });
  for (let i = 0; i < 5 && p.sent.length < 2; i++) await tick();
  const part = p.sent[1];
  assert.equal(part.kind, "blob");
  assert.equal(part.url, url);
  assert.equal(part.at, 0);
  assert.equal(part.last, true);
  assert.equal(Buffer.from(part.data, "base64").toString(), "hello, phone");
  // Larger than the bridge takes: it says so, and sends nothing of it.
  p.hear({ secret: p.sent[0].page, blob: url, max: 4 });
  for (let i = 0; i < 5 && p.sent.length < 3; i++) await tick();
  assert.equal(p.sent[2].tooLarge, true);
  assert.equal(p.sent[2].data, undefined);
}

// A finger: a tap gives video.js the pointer moves a mouse resting there would; a mouse's own
// press doesn't; a video starting to play gives them at its middle.
{
  const p = load("https://video.example/watch/1");
  p.winListeners.pointerdown({ isTrusted: true, pointerType: "touch", clientX: 120, clientY: 200 });
  const move = p.dispatched[0];
  assert.equal(move.type, "pointermove");
  assert.equal(move.clientX, 120);
  assert.equal(move.clientY, 200);
  p.winListeners.pointerdown({ isTrusted: true, pointerType: "mouse", clientX: 5, clientY: 5 });
  assert.equal(p.dispatched.length, 1, "a mouse moves by itself");
  const v = Object.assign(new p.ctx.HTMLVideoElement(), {
    getBoundingClientRect: () => ({ left: 0, top: 100, width: 400, height: 200 }),
  });
  p.listeners.play({ target: v });
  const at = p.dispatched[p.dispatched.length - 1];
  assert.equal(at.clientX, 200);
  assert.equal(at.clientY, 200);
}

console.log("page.js: all checks passed");
process.exit(0);
