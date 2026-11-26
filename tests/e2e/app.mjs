// Host-side helpers for the E2E suite: launch/kill the app, list engine processes, the shared heavy-CPU lock,
// and the self-contained debug build. Windows only. No dependencies.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, openSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import net from "node:net";
import path from "node:path";

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ------------------------------------------------------------------ processes

/** Processes by image name, with parent PID and path (Win32_Process via PowerShell/CIM). */
export function listProcs(names = ["offline-retouch.exe", "sd-server.exe"]) {
  const filter = names.map((n) => `Name='${n}'`).join(" OR ");
  const ps = `Get-CimInstance Win32_Process -Filter "${filter}" | Select-Object ProcessId,ParentProcessId,Name,ExecutablePath,CreationDate | ConvertTo-Json -Compress`;
  let out = "";
  try {
    out = execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", ps], { encoding: "utf8", windowsHide: true, timeout: 60_000 }).trim();
  } catch (e) {
    throw new Error(`process listing failed: ${e.message}`);
  }
  if (!out) return [];
  const v = JSON.parse(out);
  return (Array.isArray(v) ? v : [v]).map((p) => ({ pid: p.ProcessId, ppid: p.ParentProcessId, name: p.Name, path: p.ExecutablePath ?? "" }));
}

/** Engine processes (sd-server) started by the app with PID `appPid`. */
export function engineChildren(appPid) {
  return listProcs(["sd-server.exe"]).filter((p) => p.ppid === appPid);
}

export function isAlive(pid) {
  if (!pid) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (e) {
    return e.code === "EPERM";
  }
}

/** Hard kill (TerminateProcess), like Task Manager's "End process". Does NOT kill the process tree. */
export function killPid(pid) {
  spawnSync("taskkill.exe", ["/F", "/PID", String(pid)], { windowsHide: true, stdio: "ignore" });
}

/**
 * Kill everything this suite may have left behind: the QA app exe, and any sd-server under the
 * drive's engine folder. Safe because the suite holds the heavy lock (no other agent may run engines meanwhile).
 */
export function killAll({ exe, root }) {
  const engines = path.join(root, "app", "engines").toLowerCase();
  const killed = [];
  for (const p of listProcs()) {
    const pth = p.path.toLowerCase();
    const mine =
      (p.name.toLowerCase() === "offline-retouch.exe" && pth === path.resolve(exe).toLowerCase()) ||
      (p.name.toLowerCase() !== "offline-retouch.exe" && pth.startsWith(engines));
    if (mine) {
      killPid(p.pid);
      killed.push(`${p.name}:${p.pid}`);
    }
  }
  return killed;
}

export function portFree(port) {
  return new Promise((resolve) => {
    const s = net.createServer();
    s.once("error", () => resolve(false));
    s.once("listening", () => s.close(() => resolve(true)));
    s.listen(port, "127.0.0.1");
  });
}

export async function pickCdpPort(preferred = 9222) {
  for (let p = preferred; p < preferred + 20; p++) if (await portFree(p)) return p;
  throw new Error(`no free CDP port in ${preferred}..${preferred + 19}`);
}

/** Start the app with remote debugging enabled. Returns { child, pid, logFile }. */
export function launchApp({ exe, root, cdpPort, logFile }) {
  if (!existsSync(exe)) throw new Error(`app exe not found: ${exe} (build with --build, see docs/TESTING.md)`);
  const fd = openSync(logFile, "a");
  const child = spawn(exe, [], {
    cwd: path.dirname(exe),
    env: {
      ...process.env,
      RETOUCH_ROOT: root,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${cdpPort} --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`,
    },
    stdio: ["ignore", fd, fd],
    windowsHide: false,
  });
  child.on("error", () => {});
  return { child, pid: child.pid, logFile };
}

// ------------------------------------------------------------------ heavy lock (docs/dev/AGENTS.md rule 4)

export function lockDir(root) {
  return path.join(root, "_locks", "heavy");
}

/** Atomic mkdir lock. Waits (polling every 5 s) up to `waitMs`. */
export async function acquireLock(root, owner, { waitMs = 6 * 3600_000, log = console.log } = {}) {
  const dir = lockDir(root);
  mkdirSync(path.dirname(dir), { recursive: true });
  const t0 = Date.now();
  let announced = false;
  for (;;) {
    try {
      mkdirSync(dir);
      writeFileSync(path.join(dir, "owner"), `${owner} ${new Date().toString()}\n`);
      return;
    } catch (e) {
      if (e.code !== "EEXIST") throw e;
    }
    if (!announced) {
      let who = "?";
      try {
        who = readFileSync(path.join(dir, "owner"), "utf8").trim();
      } catch {}
      log(`heavy lock busy (held by: ${who}); waiting…`);
      announced = true;
    }
    if (Date.now() - t0 > waitMs) throw new Error("gave up waiting for the heavy lock");
    await sleep(5000);
  }
}

/**
 * Release the lock only if its owner file still names `owner` (docs/dev/AGENTS.md: never remove a lock another
 * agent holds). Returns true when released.
 */
export function releaseLock(root, owner) {
  const dir = lockDir(root);
  try {
    const who = readFileSync(path.join(dir, "owner"), "utf8");
    if (!who.startsWith(owner + " ")) return false;
    rmSync(dir, { recursive: true, force: true });
    return true;
  } catch {
    return false;
  }
}

// ------------------------------------------------------------------ build

/**
 * Self-contained debug exe with the frontend embedded (no `tauri dev`), copied to `dest` so other agents'
 * builds can't replace it while the suite runs. Must be called while holding the heavy lock.
 */
export function buildApp({ repo, dest, logFile, cargoBin = "E:\\DevTools\\cargo\\bin", log = console.log }) {
  const env = { ...process.env };
  const pathKeys = Object.keys(env).filter((k) => k.toUpperCase() === "PATH");
  const oldPath = pathKeys.map((k) => env[k]).find(Boolean) ?? "";
  for (const k of pathKeys) delete env[k];
  env.Path = `${cargoBin};${oldPath}`;
  env.CARGO_HOME = path.join(cargoBin, "..");
  env.RUSTUP_HOME = path.join(cargoBin, "..", "..", "rustup");
  const fd = openSync(logFile, "a");
  for (const cmd of ["npx vite build", "npx tauri build --debug --no-bundle"]) {
    log(`build: ${cmd}`);
    const t0 = Date.now();
    const r = spawnSync(cmd, { cwd: repo, env, shell: true, stdio: ["ignore", fd, fd], windowsHide: true });
    if (r.status !== 0) throw new Error(`build step failed (${cmd}, exit ${r.status}); see ${logFile}`);
    log(`build: ${cmd} ok in ${((Date.now() - t0) / 1000).toFixed(0)}s`);
  }
  const built = path.join("E:\\DevTools\\targets\\offline-retouch\\debug", "offline-retouch.exe");
  mkdirSync(path.dirname(dest), { recursive: true });
  copyFileSync(built, dest);
  return { built, dest, mtime: statSync(built).mtime.toISOString() };
}
