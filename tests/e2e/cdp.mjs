// Minimal Chrome DevTools Protocol driver for the app's WebView2 window (no dependencies; Node 22+).
//
//   const c = await connect(9222);
//   await c.evaluate("document.title");
//   await c.waitFor("!!document.querySelector('aside')", 60_000, "app render", { failIf: "..." });
//
// `failIf` is a page expression that returns a string (or anything truthy) when the wait should stop with an
// error instead of timing out, e.g. an error banner appeared. `abort` is a Node callback checked on every poll
// (for example "the app process died"); return a string to fail the wait.
import { writeFileSync } from "node:fs";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** First WebView2 page target on `port`. `titleMatch` guards against attaching to some other app's WebView. */
export async function findTarget(port = 9222, { timeoutMs = 120_000, titleMatch = null } = {}) {
  const t0 = Date.now();
  let last = "no response";
  while (Date.now() - t0 < timeoutMs) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      const pages = list.filter((t) => t.type === "page" && !t.url.startsWith("devtools"));
      const t = pages.find((p) => !titleMatch || titleMatch.test(p.title) || titleMatch.test(p.url));
      if (t) return t;
      last = `pages: ${pages.map((p) => `${p.title} <${p.url}>`).join(", ") || "none"}`;
    } catch (e) {
      last = e.message;
    }
    await sleep(1000);
  }
  throw new Error(`no matching WebView2 page on CDP port ${port} after ${timeoutMs / 1000}s (${last})`);
}

export async function connect(port = 9222, opts = {}) {
  const target = await findTarget(port, opts);
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((res, rej) => {
    ws.onopen = res;
    ws.onerror = () => rej(new Error("CDP websocket failed to open"));
  });
  let id = 0;
  let closed = false;
  const pending = new Map();
  const listeners = new Map(); // CDP event name -> Set(callback)
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.method && listeners.has(msg.method)) {
      for (const cb of listeners.get(msg.method)) {
        try {
          cb(msg.params);
        } catch {}
      }
    }
    if (msg.id && pending.has(msg.id)) {
      const { resolve, reject, timer } = pending.get(msg.id);
      clearTimeout(timer);
      pending.delete(msg.id);
      msg.error ? reject(new Error(JSON.stringify(msg.error))) : resolve(msg.result);
    }
  };
  ws.onclose = () => {
    closed = true;
    for (const { reject, timer } of pending.values()) {
      clearTimeout(timer);
      reject(new Error("CDP connection closed (app window gone?)"));
    }
    pending.clear();
  };

  const send = (method, params = {}, timeoutMs = 60_000) =>
    new Promise((resolve, reject) => {
      if (closed) return reject(new Error("CDP connection closed (app window gone?)"));
      const n = ++id;
      const timer = setTimeout(() => {
        pending.delete(n);
        reject(new Error(`CDP ${method} timed out after ${timeoutMs / 1000}s`));
      }, timeoutMs);
      pending.set(n, { resolve, reject, timer });
      ws.send(JSON.stringify({ id: n, method, params }));
    });

  const evaluate = async (expr) => {
    const r = await send("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) {
      throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text ?? "eval error");
    }
    return r.result.value;
  };

  const screenshot = async (file) => {
    const r = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(file, Buffer.from(r.data, "base64"));
    return file;
  };

  /** Poll `expr` until truthy. Returns { seconds, value }. Throws on timeout, failIf, abort or a closed connection. */
  const waitUntil = async (expr, timeoutMs, label, { failIf = null, abort = null, intervalMs = 500, onTick = null } = {}) => {
    const t0 = Date.now();
    let lastErr = null;
    while (Date.now() - t0 < timeoutMs) {
      if (closed) throw new Error(`${label}: CDP connection closed (app window gone?)`);
      if (abort) {
        const why = await abort();
        if (why) throw new Error(`${label}: ${why}`);
      }
      if (failIf) {
        const bad = await evaluate(failIf).catch(() => null);
        if (bad) throw new Error(`${label}: ${typeof bad === "string" ? bad : "error state detected"}`);
      }
      try {
        const v = await evaluate(expr);
        if (v) return { seconds: (Date.now() - t0) / 1000, value: v };
        lastErr = null;
      } catch (e) {
        lastErr = e;
      }
      if (onTick) await onTick((Date.now() - t0) / 1000);
      await sleep(intervalMs);
    }
    throw new Error(`timeout after ${(timeoutMs / 1000).toFixed(0)}s waiting for ${label}${lastErr ? ` (last error: ${lastErr.message})` : ""}`);
  };

  /** Old API kept for the ad-hoc scripts: resolves with the seconds waited. */
  const waitFor = async (expr, timeoutMs, label, opts) => (await waitUntil(expr, timeoutMs, label, opts)).seconds;

  const setFiles = async (selector, files) => {
    const { root } = await send("DOM.getDocument");
    const { nodeId } = await send("DOM.querySelector", { nodeId: root.nodeId, selector });
    if (!nodeId) throw new Error(`setFiles: no element for ${selector}`);
    await send("DOM.setFileInputFiles", { nodeId, files });
  };

  /** Subscribe to a CDP event (e.g. "Network.responseReceived"). Returns an unsubscribe function. */
  const on = (method, cb) => {
    if (!listeners.has(method)) listeners.set(method, new Set());
    listeners.get(method).add(cb);
    return () => listeners.get(method)?.delete(cb);
  };

  return {
    target,
    send,
    on,
    evaluate,
    screenshot,
    waitFor,
    waitUntil,
    setFiles,
    get closed() {
      return closed;
    },
    close: () => {
      try {
        ws.close();
      } catch {}
    },
  };
}

// Helpers injected into the page (kept for the ad-hoc scripts; the suite uses ui.mjs, which installs a superset).
export const PAGE_HELPERS = `
window.__t = {
  btn: (text) => [...document.querySelectorAll('button')].find(b => b.textContent.trim().includes(text)),
  type: (el, value) => {
    const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  },
  enter: (el) => el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true })),
  text: () => document.body.innerText,
};
true`;
