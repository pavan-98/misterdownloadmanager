// What Mister Download Manager's own browser on Android adds to each page and frame, before the
// page's own scripts run (Browser.kt, WebViewCompat.addDocumentStartJavaScript):
//
// - the browser add-on's download button over videos: extension/video.js itself, unchanged,
//   given the few extension APIs it uses (`browser.runtime`, `.i18n`, `.storage`) by this
//   script, which answers its messages as the add-on's background does (extension/background.js
//   `pageMessage`) and asks the app what only it knows (the native messages the add-on sends its
//   host, answered by crates/nmhost's same code inside the app);
// - a form's posted fields, kept for the download it may start (the WebView's download listener
//   gets no body);
// - a file the page made itself (a `blob:` address no other program can fetch), read here in
//   parts when the app asks for it.
//
// Everything goes through one bridge (WebViewCompat.addWebMessageListener, BrowserBridge.kt).
// This page says hello first, with the key only this script holds, and a secret it makes for
// itself; the bridge then answers only messages with that secret, from the origin the WebView
// says they come from, and every answer carries it back. The bridge, the key, the secret and the
// API object video.js gets live only inside this function: the page's own scripts, which run
// after it, can't reach them (the bridge's global name is taken away at once).
//
// Browser.kt fills in the four values in double underscores before injecting it.
(() => {
  "use strict";
  if (!/^https?:$/.test(location.protocol) && location.href !== "about:blank" && location.href !== "about:srcdoc") return;
  const bridge = globalThis["__MDM_BRIDGE__"];
  if (!bridge || typeof bridge.postMessage !== "function") return;
  try {
    delete globalThis["__MDM_BRIDGE__"];
  } catch {
    // Kept where the WebView doesn't let it go: it still answers nothing without the secret.
  }
  const KEY = "__MDM_SECRET__";
  const SECRET = Array.from(crypto.getRandomValues(new Uint8Array(32)), (b) => b.toString(16).padStart(2, "0")).join("");
  const MESSAGES = __MDM_MESSAGES__;
  // Taken now, before any of the page's scripts could replace them.
  const post = bridge.postMessage.bind(bridge);
  const listen = bridge.addEventListener.bind(bridge);
  const stringify = JSON.stringify;
  const parse = JSON.parse;
  const toBase64 = (bytes) => {
    let s = "";
    for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(s);
  };

  // ---- the bridge: each question has an id, its answer comes back with it ----
  const waiting = new Map();
  let next = 1;
  const send = (kind, body) => post(stringify({ secret: SECRET, kind, origin: location.origin, ...body }));
  const ask = (kind, body, ms = 30000) =>
    new Promise((resolve) => {
      const id = next++;
      waiting.set(id, resolve);
      send(kind, { id, ...body });
      setTimeout(() => {
        if (waiting.delete(id)) resolve({ ok: false });
      }, ms);
    });
  const blobs = new Map();
  post(stringify({ kind: "hello", secret: KEY, page: SECRET, origin: location.origin }));
  listen("message", (e) => {
    let m;
    try {
      m = parse(e.data);
    } catch {
      return;
    }
    if (!m || m.secret !== SECRET) return;
    if (m.id && waiting.has(m.id)) {
      const resolve = waiting.get(m.id);
      waiting.delete(m.id);
      resolve(m.reply || { ok: false });
    } else if (m.blob) {
      readBlob(m.blob, m.max);
    }
  });

  // ---- a form's posted fields (application/x-www-form-urlencoded only) ----
  document.addEventListener(
    "submit",
    (e) => {
      const form = e.target;
      if (!(form instanceof HTMLFormElement) || (form.method || "").toLowerCase() !== "post") return;
      const type = (form.enctype || "application/x-www-form-urlencoded").toLowerCase();
      if (type !== "application/x-www-form-urlencoded") return;
      try {
        const data = new FormData(form, e.submitter || undefined);
        const fields = new URLSearchParams();
        for (const [k, v] of data) if (typeof v === "string") fields.append(k, v);
        send("form", { url: new URL(form.action || location.href, location.href).href, post: fields.toString() });
      } catch {
        // A form the page took apart while it was sent.
      }
    },
    true,
  );

  // ---- a file the page made itself: its blob kept by address, read in parts on request ----
  const makeUrl = URL.createObjectURL;
  const dropUrl = URL.revokeObjectURL;
  URL.createObjectURL = function (obj) {
    const url = makeUrl.apply(this, arguments);
    if (obj instanceof Blob) blobs.set(url, obj);
    return url;
  };
  // A page often lets its address go right after the click that downloads it: the file is kept
  // a minute more, for the app's question.
  URL.revokeObjectURL = function (url) {
    setTimeout(() => blobs.delete(url), 60000);
    return dropUrl.apply(this, arguments);
  };
  const PART = 512 * 1024;
  async function readBlob(url, max) {
    const blob = blobs.get(url);
    if (!blob) return;
    if (blob.size > max) return send("blob", { url, size: blob.size, tooLarge: true });
    for (let at = 0; at < blob.size || at === 0; at += PART) {
      const bytes = new Uint8Array(await blob.slice(at, at + PART).arrayBuffer());
      send("blob", { url, size: blob.size, at, data: toBase64(bytes), type: blob.type, last: at + PART >= blob.size });
      if (blob.size === 0) break;
    }
  }

  // ---- what video.js asks of the add-on's background, answered as it answers ----
  const web = (u) => typeof u === "string" && /^https?:\/\//i.test(u);
  const siteOf = (u) => {
    try {
      return new URL(u).hostname;
    } catch {
      return "";
    }
  };
  const ALIASES = { "fb.watch": "facebook.com", "twitter.com": "x.com" };
  const siteKey = (u) => {
    const host = siteOf(u).replace(/^(www|m|mobile|web|touch|old|new|sh|music|geo|player)\./, "");
    return ALIASES[host] || host;
  };
  const isYouTube = (u) => /(^|\.)(youtube\.com|youtube-nocookie\.com|youtu\.be)$/i.test(siteOf(u));
  // The page this frame is (a frame its page wrote itself is its page's), and the tab's address
  // as far as a frame can know it (its top origin).
  const top = window === window.top;
  const ancestors = location.ancestorOrigins;
  const tabOrigin = !top && ancestors && ancestors.length ? ancestors[ancestors.length - 1] + "/" : "";
  const page = () => {
    if (web(location.href)) return location.href;
    try {
      return web(window.parent.location.href) ? window.parent.location.href : null;
    } catch {
      return null;
    }
  };
  // The video's own address: as the add-on's `videoAddress` (YouTube's watch page as video.js
  // names it: the app's frame has no player to ask).
  const target = (m, p) => {
    const named = web(m.url) ? m.url : "";
    let own;
    if (isYouTube(p)) own = isYouTube(named) ? named : "";
    else if (m.url === null) own = "";
    else own = named && siteKey(named) === siteKey(p) ? named : p;
    const file = web(m.src) ? m.src : "";
    if (!own && !file) return null;
    const post = !isYouTube(p) && Boolean(own) && own !== p;
    const feed = !isYouTube(p) && m.url === null;
    return {
      own: own || p,
      src: file,
      file,
      post: post ? own : "",
      title: !post && !feed && typeof m.title === "string" ? m.title.slice(0, 300) : "",
      referrer: tabOrigin && tabOrigin !== own ? tabOrigin : "",
    };
  };
  // A native message, as the add-on sends its host; the app adds the WebView's cookies for the
  // addresses in `cookiesFor`, its User-Agent and private browsing.
  const native = (msg, cookiesFor = []) => ask("native", { msg, cookiesFor: cookiesFor.filter(web) });
  const token = (t) => typeof t === "string" && t.length > 0 && t.length <= 200;

  async function pageMessage(m) {
    const p = page();
    if (!m || typeof m.type !== "string") return { ok: false };
    if (m.type === "panel") {
      if (!p) return { on: false, compact: false };
      const r = await native({ panel: true, url: p, ...(tabOrigin && siteOf(tabOrigin) !== siteOf(p) ? { referrer: tabOrigin } : {}) });
      return {
        on: Boolean(r.ok),
        compact: Boolean(r.ok && r.compact),
        ...(r.ok && r.full === true ? { full: true } : {}),
        ...(r.ok && (r.scale === 80 || r.scale === 120) ? { scale: r.scale } : {}),
      };
    }
    if (m.type === "video-lookup" && p) {
      const v = target(m, p);
      if (!v) return { ok: false, why: isYouTube(p) ? "unnamed" : "feed" };
      const r = await native(
        {
          videoLookup: {
            page: v.own,
            ...(v.src ? { src: v.src } : {}),
            ...(v.title ? { title: v.title } : {}),
            ...(v.referrer ? { referrer: v.referrer } : {}),
          },
        },
        [v.own, v.src],
      );
      if (r.lookup && typeof r.lookup === "object") return { lookup: r.lookup, show: v.src || v.own, ...(v.post ? { post: v.post } : {}) };
      return { fallback: true };
    }
    if (m.type === "video-poll") {
      if (!token(m.token)) return { lookup: { state: "gone" } };
      const r = await native({ videoPoll: { token: m.token } });
      return { lookup: r.lookup && typeof r.lookup === "object" ? r.lookup : { state: "gone" } };
    }
    if (m.type === "video-pick") {
      if (!token(m.token) || !Number.isInteger(m.choice) || m.choice < 0) return { fallback: true };
      const r = await native({ videoPick: { token: m.token, choice: m.choice } });
      return r.lookup && typeof r.lookup === "object" ? { lookup: r.lookup } : { fallback: true };
    }
    if (m.type === "video" && p) {
      const v = target(m, p);
      if (!v) return { ok: false, why: isYouTube(p) ? "unnamed" : "feed" };
      const direct = Boolean(m.direct) && Boolean(v.file) && v.file === v.src;
      const r = await native(
        {
          video: true,
          url: v.own,
          ...(v.src ? { src: v.src } : {}),
          ...(direct ? { direct: true } : {}),
          title: v.title,
          referrer: v.referrer,
          ...(!direct && Number.isInteger(m.part) && m.part >= 0 ? { part: m.part } : {}),
        },
        [v.own, v.src],
      );
      return { ok: Boolean(r.ok), why: r.why, ...(r.ok && direct ? { show: v.src } : {}) };
    }
    if (m.type === "show-download" && web(m.address)) return { ok: Boolean((await native({ showDownload: m.address })).ok) };
    if (m.type === "show-site" && p) return { ok: Boolean((await native({ showSite: siteOf(p) })).ok) };
    if (m.type === "hide-site" && p) return { ok: Boolean((await native({ hideSite: siteOf(p) })).ok) };
    if (m.type === "options") return { ok: Boolean((await native({ openOptions: true })).ok) };
    // The post a video in a feed sits in, on this page's site: opened here (one tab).
    if (m.type === "open-post" && p && web(m.url) && siteKey(m.url) === siteKey(p)) {
      window.top.location.href = m.url;
      return { ok: true };
    }
    // MDM is this browser: nothing to get. The add-on's messages between a tab's frames (Google
    // Drive's player, full screen) have no second frame to tell here.
    return { ok: false };
  }

  // ---- the extension APIs video.js uses ----
  const stored = {};
  const message = (key, subs) => {
    const entry = MESSAGES && MESSAGES[key];
    if (!entry || typeof entry.message !== "string") return "";
    const list = Array.isArray(subs) ? subs : subs === undefined ? [] : [subs];
    return entry.message.replace(/\$(\d)/g, (_, n) => (list[n - 1] === undefined ? "" : String(list[n - 1])));
  };
  const api = {
    runtime: {
      id: "mister-download-manager",
      sendMessage: (m) => pageMessage(m).catch(() => ({ ok: false })),
      onMessage: { addListener() {}, removeListener() {} },
    },
    i18n: { getMessage: message, getUILanguage: () => navigator.language },
    storage: {
      local: {
        get: async (defaults) => ({ ...(defaults || {}), ...stored }),
        set: async (items) => {
          Object.assign(stored, items);
        },
      },
      onChanged: { addListener() {}, removeListener() {} },
    },
  };

  // ---- a finger, for video.js: it shows its button where the mouse moves over a video ----
  // A phone has no mouse: a tap gives no pointer move at all, so the button never showed. A tap
  // (or a touch that starts a scroll) gives video.js the moves a mouse resting there would, for a
  // few seconds, and a video that starts playing gives them at its middle, so the button shows on
  // the video being watched. video.js answers them as it answers a mouse's (its own button's taps
  // are the finger's own, trusted events).
  const moveAt = (x, y) => {
    try {
      dispatchEvent(new PointerEvent("pointermove", { clientX: x, clientY: y, pointerType: "mouse", bubbles: true }));
    } catch {
      // A page that replaced PointerEvent: no button from a finger.
    }
  };
  let resting = 0;
  const restAt = (x, y, ms = 4000) => {
    clearInterval(resting);
    const until = Date.now() + ms;
    let k = 0;
    moveAt(x, y);
    // Moves a hair apart: video.js takes a move to the same point as none.
    resting = setInterval(() => {
      if (Date.now() > until) return clearInterval(resting);
      k += 1;
      moveAt(x + (k % 2 ? 0.5 : 0), y);
    }, 700);
  };
  addEventListener(
    "pointerdown",
    (e) => {
      if (e.isTrusted && e.pointerType !== "mouse") restAt(e.clientX, e.clientY);
    },
    { capture: true, passive: true },
  );
  document.addEventListener(
    "play",
    (e) => {
      const v = e.target;
      if (!(v instanceof HTMLVideoElement)) return;
      const r = v.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) restAt(r.left + r.width / 2, r.top + r.height / 2, 5000);
    },
    true,
  );

  // ---- Trusted Types, for video.js's button ----
  // A site that requires Trusted Types for HTML (YouTube, Vimeo...) refused video.js's button: it
  // writes its button's HTML into its own shadow root, and in the WebView its script runs in the
  // page's world, where the page's rule applies (the browser add-on's runs in a world of its own,
  // where it doesn't). That one write, into a shadow root whose host is video.js's button, goes
  // through a policy of MDM's own; every other write on the page is the page's, untouched.
  if (globalThis.trustedTypes && typeof trustedTypes.createPolicy === "function") {
    let policy = null;
    try {
      policy = trustedTypes.createPolicy("mdm-video-button", { createHTML: (html) => html });
    } catch {
      // A page that lists the policies it allows: video.js's button can't show there.
    }
    const set = policy && Object.getOwnPropertyDescriptor(ShadowRoot.prototype, "innerHTML");
    if (set && set.set) {
      const write = set.set;
      Object.defineProperty(ShadowRoot.prototype, "innerHTML", {
        ...set,
        set(html) {
          const ours = typeof html === "string" && this.host && this.host.localName === "mdm-video-button";
          write.call(this, ours ? policy.createHTML(html) : html);
        },
      });
    }
  }

  // video.js, the add-on's own, run with `globalThis` its world: `browser` is this API, and the
  // page's own globals are untouched.
  // A frame where it can't start (a page that allows only its own Trusted Types policies) is left
  // as it is.
  try {
    (function (globalThis) {
      /*__MDM_VIDEO_JS__*/
    })({ browser: api, chrome: undefined });
  } catch {
    // No button in this frame.
  }
})();
