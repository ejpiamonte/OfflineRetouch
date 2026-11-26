// End-to-end test of the Edit screen, driven over CDP like a user would:
//   1. first-run notice, 2. open a picture through the file picker, 3. paint the top half,
//   4. retouch with the recommended model (SD 1.5 on a low/mid PC), 5. result + before/after + history,
//   6. "Keep editing this result", 7. (--instruct) instruction edit with FLUX.2 klein: "make the background blue",
//   8. Job Object: killing the app leaves no sd-server behind.
//
// Usage: node tests/e2e/edit-test.mjs [--exe <path>] [--root E:\OfflineRetouch-Drive] [--image <png>] [--instruct]
import path from "node:path";
import { existsSync, mkdirSync } from "node:fs";
import { connect } from "./cdp.mjs";
import { engineChildren, isAlive, killAll, killPid, launchApp, pickCdpPort, sleep } from "./app.mjs";

const arg = (name, dflt) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : dflt;
};
const exe = arg("--exe", "E:\\DevTools\\targets\\offline-retouch\\debug\\offline-retouch.exe");
const root = arg("--root", "E:\\OfflineRetouch-Drive");
const image = arg("--image", "E:\\USB-AI-Drive\\data\\images\\65f6e2548d4c414abec1c9a6064a04cd.png");
const instruct = process.argv.includes("--instruct");
const out = path.join(root, "_qa", "edit");
mkdirSync(out, { recursive: true });

const results = [];
const step = async (name, fn) => {
  const t0 = Date.now();
  try {
    const info = await fn();
    results.push({ name, ok: true, s: (Date.now() - t0) / 1000, info });
    console.log(`PASS ${name} (${((Date.now() - t0) / 1000).toFixed(1)}s) ${info ? JSON.stringify(info) : ""}`);
  } catch (e) {
    results.push({ name, ok: false, s: (Date.now() - t0) / 1000, info: String(e.message ?? e) });
    console.log(`FAIL ${name}: ${e.message ?? e}`);
    throw e;
  }
};

const H = `
window.__e = {
  btn: (text) => [...document.querySelectorAll('main > div:not(.invisible) button, [role=dialog] button, .fixed button')].find(b => b.offsetParent && b.textContent.trim().includes(text)),
  click: (text) => { const b = __e.btn(text); if (!b) throw new Error('no button: ' + text); b.click(); return true; },
  page: () => [...document.querySelectorAll('main > div')].find(d => !d.classList.contains('invisible')),
  type: (el, value) => {
    const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  },
  error: () => { const e = __e.page()?.querySelector('.text-red-300'); return e && e.offsetParent ? e.innerText.trim() : null; },
  invoke: (cmd, args = {}) => window.__TAURI_INTERNALS__.invoke(cmd, args),
};
true`;

killAll({ exe, root });
const port = await pickCdpPort(9333);
const app = launchApp({ exe, root, cdpPort: port, logFile: path.join(out, "app-stdout.log") });
let c;
try {
  await step("launch", async () => {
    c = await connect(port, { titleMatch: /OfflineRetouch/ });
    await c.waitFor(`document.querySelector('aside') !== null`, 60_000, "app shell");
    await c.evaluate(H);
    return { pid: app.pid };
  });

  await step("first-run notice", async () => {
    const shown = await c.evaluate(`document.body.innerText.includes('Welcome to OfflineRetouch')`);
    if (shown) {
      await c.evaluate(`(() => { const cb = document.querySelector('.fixed input[type=checkbox]'); cb.click(); return true; })()`);
      await c.evaluate(`__e.click('Start')`);
      await c.waitFor(`!document.body.innerText.includes('Welcome to OfflineRetouch')`, 10_000, "notice closed");
    }
    return { shown };
  });

  let modelName;
  await step("open picture", async () => {
    if (!existsSync(image)) throw new Error(`test image missing: ${image}`);
    await c.setFiles('main input[type=file]', [image]);
    await c.waitFor(`!!__e.page().querySelector('img[alt="Picture to edit"]')`, 20_000, "picture shown");
    // The app remembers the last model used; this test starts from the recommended one.
    await c.evaluate(`(() => { const s = __e.page().querySelector('select'); const o = [...s.options].find(o => o.textContent.includes('(recommended)'));
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(s, o.value); s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await sleep(300);
    modelName = await c.evaluate(`__e.page().querySelector('select').selectedOptions[0].textContent.trim()`);
    await c.screenshot(path.join(out, "01-opened.png"));
    return { model: modelName };
  });

  const retouch = await c.evaluate(`!!__e.page().querySelector('canvas')`);
  await step("paint top half", async () => {
    if (!retouch) return { skipped: "recommended model is an instruction editor (no brush)" };
    const r = await c.evaluate(`(() => { const b = __e.page().querySelector('canvas').getBoundingClientRect(); return { x: b.x, y: b.y, w: b.width, h: b.height }; })()`);
    for (let row = 0; row < 6; row++) {
      const y = r.y + r.h * (0.04 + row * 0.08);
      await c.send("Input.dispatchMouseEvent", { type: "mousePressed", x: r.x + 4, y, button: "left", clickCount: 1 });
      for (let k = 1; k <= 10; k++) await c.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: r.x + (r.w - 8) * (k / 10) + 4, y, button: "left", buttons: 1 });
      await c.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: r.x + r.w - 4, y, button: "left", clickCount: 1 });
    }
    const clearEnabled = await c.evaluate(`!__e.btn('Clear').disabled`);
    if (!clearEnabled) throw new Error("painting did not register (Clear still disabled)");
    await c.screenshot(path.join(out, "02-painted.png"));
    return { canvas: `${Math.round(r.w)}x${Math.round(r.h)}` };
  });

  const runEdit = async (prompt, label, timeoutMs) => {
    const before = (await c.evaluate(`__e.invoke('list_images')`)).length;
    await c.evaluate(`__e.type(__e.page().querySelector('textarea'), ${JSON.stringify(prompt)})`);
    await c.evaluate(`__e.click('Apply edit')`);
    await c.waitFor(`!!__e.btn('Cancel')`, 20_000, "job started");
    let shot = false;
    const { seconds } = await c.waitUntil(`!!__e.btn('Keep editing this result')`, timeoutMs, `${label} result`, {
      failIf: `__e.error()`,
      intervalMs: 1000,
      onTick: async (s) => {
        if (!shot && s > 8) {
          shot = true;
          await c.screenshot(path.join(out, `${label}-progress.png`));
        }
      },
    });
    await c.screenshot(path.join(out, `${label}-done.png`));
    const items = await c.evaluate(`__e.invoke('list_images')`);
    if (items.length !== before + 1) throw new Error(`history has ${items.length} items, expected ${before + 1}`);
    const rec = items[0];
    if (!rec.params.mode || !rec.params.source) throw new Error(`record lacks edit params: ${JSON.stringify(rec.params)}`);
    if (!existsSync(path.join(root, "data", "images", rec.file))) throw new Error("result file missing");
    if (!existsSync(path.join(root, "data", "uploads", rec.params.source))) throw new Error("source upload missing");
    const beforeAfter = await c.evaluate(`!!__e.page().querySelector('input[aria-label="Compare before and after"]')`);
    return { seconds, mode: rec.params.mode, masked: rec.params.masked, size: `${rec.params.width}x${rec.params.height}`, engine_s: rec.params.seconds, backend: rec.params.backend, beforeAfter };
  };

  await step("apply edit (recommended model)", () => runEdit(retouch ? "bright clear blue sky with a few white clouds" : "Make the background solid blue.", "03-retouch", 15 * 60_000));

  await step("keep editing this result", async () => {
    await c.evaluate(`__e.click('Keep editing this result')`);
    await c.waitFor(`!!__e.page().querySelector('img[alt="Picture to edit"]') && __e.page().querySelector('img[alt="Picture to edit"]').src.startsWith('data:')`, 15_000, "result loaded as new source");
    return null;
  });

  await step("re-open the same file (back to the original)", async () => {
    const shown = `__e.page().querySelector('img[alt="Picture to edit"]')?.src`;
    const before = await c.evaluate(shown);
    await c.setFiles('main input[type=file]', [image]);
    await c.waitFor(`(${shown}) !== ${JSON.stringify(before)}`, 10_000, "original picture loaded again");
    return null;
  });

  if (instruct) {
    await step("instruction edit (FLUX.2 klein)", async () => {
      // Back to the original picture, then switch model.
      await c.setFiles('main input[type=file]', [image]);
      await c.waitFor(`!!__e.page().querySelector('img[alt="Picture to edit"]')`, 20_000, "picture shown");
      const ok = await c.evaluate(`(() => { const s = __e.page().querySelector('select'); const o = [...s.options].find(o => o.textContent.includes('FLUX.2 klein')); if (!o) return false;
        Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(s, o.value); s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
      if (!ok) throw new Error("FLUX.2 klein not in the model list");
      await c.waitFor(`!__e.page().querySelector('canvas')`, 5_000, "brush hidden for instruction model");
      await c.evaluate(`__e.btn('512×512')?.click() ?? true`);
      await c.evaluate(`__e.type(__e.page().querySelector('textarea'), '')`);
      return runEdit("Change the background to a solid plain blue color. Keep the fox exactly the same.", "04-instruct", 45 * 60_000);
    });
  }

  await step("job object cleanup", async () => {
    const kids = engineChildren(app.pid).map((p) => p.pid);
    killPid(app.pid);
    const t0 = Date.now();
    while (Date.now() - t0 < 10_000) {
      if (kids.every((k) => !isAlive(k))) return { engines: kids.length, cleared_s: (Date.now() - t0) / 1000 };
      await sleep(250);
    }
    throw new Error(`engine processes still alive: ${kids.filter(isAlive)}`);
  });
} catch {
  // reported above
} finally {
  c?.close();
  killAll({ exe, root });
  const failed = results.filter((r) => !r.ok).length;
  console.log(`\n${results.length - failed}/${results.length} passed. Screenshots: ${out}`);
  process.exit(failed ? 1 : 0);
}
