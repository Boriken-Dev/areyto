// A secret revealed, hidden, copied and cleared (`SecretText`, `copySecret`). The page is `app/` with `?secret` (build it first).
//
//   cd app && flutter build web --release
//   CANEY_BROWSER=path/to/chrome CANEY_PAGE=app/build/web node secret.mjs
//
// `CANEY_DRIVER=bidi` drives Firefox over WebDriver BiDi (`bidi.mjs`) instead of Chrome or Edge over the DevTools protocol (`cdp.mjs`).
// On Linux with no display it uses the browser's own clipboard. Anywhere else, where a browser that is not headless would have the person's,
// the page is given a stand-in for it before it loads, and the cases that need the real one are left out. `CANEY_ROUNDS` says how often another
// page copies and the first is in front again at once, of which a browser may say nothing: 3.
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";

const { CANEY_BROWSER: browser, CANEY_PAGE: pageDir, CANEY_DRIVER: driver = "cdp" } = process.env;
const { launch } = await import(driver === "bidi" ? "./bidi.mjs" : "./cdp.mjs");
const rounds = Number(process.env.CANEY_ROUNDS ?? 3);
if (!browser || !pageDir) throw new Error("set CANEY_BROWSER and CANEY_PAGE");
const real = process.platform === "linux" && !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".json": "application/json", ".wasm": "application/wasm", ".otf": "font/otf", ".ttf": "font/ttf", ".png": "image/png", ".css": "text/css" };
const root = path.resolve(pageDir);
const server = http.createServer((request, response) => {
  const name = decodeURIComponent(new URL(request.url, "http://x").pathname).replace(/^\/+/, "") || "index.html";
  if (name === "other") {
    response.writeHead(200, { "content-type": "text/html" }).end("<!doctype html><title>other</title><p>another page</p>");
    return;
  }
  const file = path.join(root, name);
  if (!file.startsWith(root) || !existsSync(file) || !statSync(file).isFile()) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { "content-type": TYPES[path.extname(name)] ?? "application/octet-stream", "cache-control": "no-store" });
  response.end(readFileSync(file));
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const origin = `http://127.0.0.1:${server.address().port}`;

// A clipboard of the page alone, which tells of changes where the browser's own does.
const standIn = `
  if (navigator.clipboard) {
    const held = { text: "nothing" };
    const clipboard = new EventTarget();
    if ("onclipboardchange" in navigator.clipboard) clipboard.onclipboardchange = null;
    const put = (text, told = true) => {
      held.text = text;
      if (told) setTimeout(() => clipboard.dispatchEvent(new Event("clipboardchange")), 30);
    };
    clipboard.write = async ([item]) => put(await (await item.getType("text/plain")).text());
    clipboard.writeText = async (text) => put(text);
    clipboard.readText = async () => held.text;
    clipboard.read = async () => { throw new Error("not read here"); };
    Object.defineProperty(navigator, "clipboard", { value: clipboard, configurable: true });
    document.execCommand = () => false;
    window.standIn = { put };
  }`;

const work = mkdtempSync(path.join(tmpdir(), "caney-secret-"));
let chrome;
let exitCode = 1;
const watchdog = setTimeout(() => {
  console.log("FAILED: the run took too long");
  process.exit(1);
}, 240_000 + rounds * 8_000);

const outcomes = [];
async function check(name, run) {
  try {
    await run();
    outcomes.push({ name, status: "pass" });
    console.log(`ok   ${name}`);
  } catch (error) {
    outcomes.push({ name, status: "fail" });
    console.log(`FAIL ${name}: ${error.message}`);
  }
}
function expect(condition, detail) {
  if (!condition) throw new Error(detail);
}
async function waitFor(what, test, ms = 8_000) {
  const until = Date.now() + ms;
  for (;;) {
    let last;
    try {
      last = await test();
    } catch (error) {
      if (Date.now() > until) throw new Error(`timed out waiting for ${what}: ${error.message}`);
    }
    if (last) return last;
    if (Date.now() > until) throw new Error(`timed out waiting for ${what}`);
    await sleep(100);
  }
}

try {
  chrome = await launch({ path: browser, profile: path.join(work, "profile") });
  const page = await chrome.newPage();
  if (!real) await page.before(standIn);
  await page.front();
  await page.navigate(`${origin}/?secret`);

  // Everything the document of [target] holds, the roots of its elements too.
  const all = (target) => target.run(`(() => {
    const out = [];
    const visit = (root) => {
      out.push(root.innerHTML);
      for (const each of root.querySelectorAll("*")) if (each.shadowRoot) visit(each.shadowRoot);
    };
    visit(document.documentElement);
    return out.join("\\n");
  })()`);
  // Where the smallest thing is that a screen reader calls [name], in the document of [target].
  const rectOf = async (target, name) => JSON.parse(await target.run(`(() => {
    const found = [];
    const visit = (root) => {
      for (const each of root.querySelectorAll("*")) {
        if (each.shadowRoot) visit(each.shadowRoot);
        if (!each.tagName.toLowerCase().startsWith("flt-semantics")) continue;
        const said = (each.getAttribute("aria-label") ?? "") + " " + (each.children.length === 0 || each.querySelector("flt-semantics") === null ? each.textContent : "");
        if (!said.includes(${JSON.stringify(name)})) continue;
        const { x, y, width, height } = each.getBoundingClientRect();
        found.push({ x, y, w: width, h: height });
      }
    };
    visit(document);
    found.sort((a, b) => a.w * a.h - b.w * b.h);
    return JSON.stringify(found[0] ?? null);
  })()`));
  const seen = (target, name, ms) => waitFor(`"${name}"`, () => rectOf(target, name), ms);
  async function click(target, name) {
    const rect = await seen(target, name);
    const [x, y] = [Math.round(rect.x + rect.w / 2), Math.round(rect.y + rect.h / 2)];
    await target.front();
    await target.pointer("move", x, y);
    await target.pointer("down", x, y);
    await target.pointer("up", x, y);
  }
  const text = (target) => target.run("navigator.clipboard.readText()", { gesture: true });

  await waitFor("the page", () => rectOf(page, "Password: hidden"), 60_000).catch((error) => {
    throw new Error(`${error.message}; the page's console: ${page.logs.slice(-8).join(" // ")}`);
  });
  const agent = await page.run("navigator.userAgent");
  console.log(`browser: ${(agent.match(/Edg\/[\d.]+/) ?? agent.match(/Firefox\/[\d.]+/) ?? agent.match(/Chrome\/[\d.]+/))?.[0] ?? agent} (${chrome.name}), driver ${driver}, ${real ? "its own clipboard" : "a stand-in for the clipboard"}\n`);
  if (real) await chrome.allowClipboard(origin);
  else if (!(await page.run("Boolean(window.standIn)"))) throw new Error("the stand-in for the clipboard is not there: nothing is copied");
  const told = await page.run("'onclipboardchange' in navigator.clipboard");
  const other = await chrome.newPage();
  await other.navigate(`${origin}/other`);
  await page.front();
  // Another program copies, here a page beside, and the page is told nothing of it where that is in the script's hands.
  const others = async (words) => {
    await other.front();
    if (!real) return page.run(`standIn.put(${JSON.stringify(words)}, false)`);
    await other.run(`navigator.clipboard.writeText(${JSON.stringify(words)})`, { gesture: true });
  };

  const places = [["the page", page, "page"]];
  if (real) {
    const before = new Set(await chrome.pageIds());
    await click(page, "Open window");
    const id = await waitFor("the window", async () => (await chrome.pageIds()).find((each) => !before.has(each)));
    places.push(["a window", await chrome.attach(id), "window"]);
  }
  for (const [where, target, which] of places) {
    const secret = `hunter2-${which}`;
    await check(`${where}: it is hidden, and nothing of it is in the document`, async () => {
      await seen(target, "Password: hidden");
      expect(!(await all(target)).includes("hunter2"), "it is there");
    });
    await check(`${where}: a press reveals it, the same button hides it`, async () => {
      await click(target, "Show Password");
      await seen(target, `Password: ${secret}`);
      await click(target, "Hide Password");
      await seen(target, "Password: hidden");
      expect(!(await all(target)).includes("hunter2"), "it is there still");
    });
    await check(`${where}: it hides by itself, and nothing of it is left`, async () => {
      await click(target, "Show Password");
      await seen(target, `Password: ${secret}`);
      await sleep(4_500);
      await seen(target, "Password: hidden", 1_000);
      expect(!(await all(target)).includes("hunter2"), "it is there still");
    });
    await check(`${where}: one that is not to be had says so`, async () => {
      await click(target, "Show Locked");
      await seen(target, "Not available now");
    });
    await check(`${where}: a copy is there, though it was fetched after the click, and is ${told ? "cleared as its time is up" : "said to stay"}`, async () => {
      await click(target, "Copy Password");
      await seen(target, told ? "Copied, cleared in 3 s if you stay" : "It stays on the clipboard");
      expect((await text(target)) === secret, `it holds "${await text(target)}"`);
      await sleep(4_500);
      const now = await text(target);
      expect(told ? !now.includes("hunter2") : now === secret, `it holds "${now}"`);
    });
    if (!told) {
      await check(`${where}: a press clears it`, async () => {
        await click(target, "Clear the clipboard");
        await seen(target, "Cleared");
        expect(!(await text(target)).includes("hunter2"), `it holds "${await text(target)}"`);
      });
    }
    await check(`${where}: what others copied since stays, ${rounds} times`, async () => {
      for (let round = 1; round <= rounds; round++) {
        await click(target, "Copy Password");
        await waitFor("the copy", async () => (await text(target)) === secret);
        await sleep(300);
        await others(`theirs ${round}`);
        await target.front();
        await sleep(3_500);
        expect((await text(target)) === `theirs ${round}`, `in round ${round} it holds ${JSON.stringify(await text(target))}`);
      }
    });
    await check(`${where}: what the app copied since stays`, async () => {
      await click(target, "Copy Password");
      await waitFor("the copy", async () => (await text(target)) === secret);
      await click(target, "Copy other");
      await sleep(4_500);
      expect((await text(target)) === "the app's own", `it holds "${await text(target)}"`);
    });
    await check(`${where}: a secret with no time stays`, async () => {
      await click(target, "Copy Kept");
      await seen(target, "It stays on the clipboard");
      await sleep(4_500);
      expect((await text(target)) === "hunter2-kept", `it holds "${await text(target)}"`);
    });
  }
  if (told) {
    await check("one whose page was left stays, is said to, and goes by a press", async () => {
      await click(page, "Copy Password");
      await seen(page, "Copied, cleared in 3 s if you stay");
      await other.front();
      await waitFor("the page to be out of use", async () => !(await page.run("document.hasFocus()")), 3_000);
      await sleep(4_500);
      await page.front();
      await seen(page, "It stays on the clipboard");
      await sleep(2_000);
      expect((await text(page)) === "hunter2-page", `it holds "${await text(page)}"`);
      await click(page, "Clear the clipboard");
      await seen(page, "Cleared");
      expect(!(await text(page)).includes("hunter2"), `it holds "${await text(page)}"`);
    });
  }
  if (real) {
    // What the browser allows a page, for MEASURED.md: nothing here is a rule of caney's.
    const tries = async (what, target, call, gesture) => {
      const came = await target.run(`(${call}).then(() => "done", (error) => error.name)`, { gesture });
      console.log(`     ${what}: ${came}`);
    };
    const bare = await chrome.newPage();
    await bare.navigate(`${origin}/other`);
    await bare.front();
    await tries("a write by a page in front that was never pressed", bare, "navigator.clipboard.writeText('a')", false);
    await sleep(6_000);
    await page.front();
    await sleep(6_000);
    await tries("a write by a page in front, long after a press", page, "navigator.clipboard.writeText('b')", false);
    await tries("an empty text", page, "navigator.clipboard.writeText('')", true);
    console.log(`     the clipboard then: ${JSON.stringify(await text(page))}`);
    await other.front();
    await sleep(300);
    await tries("a write by a page behind", page, "navigator.clipboard.writeText('c')", false);
    await page.front();
  }
  await check("nothing was said on the console", async () => {
    const said = page.logs.filter((line) => !line.startsWith("debug:") && !line.includes("CPU-only rendering"));
    expect(said.length === 0, said.join(" // "));
  });

  const count = (status) => outcomes.filter((each) => each.status === status).length;
  console.log(`\n${count("pass")} passed, ${count("fail")} failed`);
  exitCode = count("fail") === 0 ? 0 : 1;
} catch (error) {
  console.log(`FAILED: ${error.stack ?? error}`);
} finally {
  clearTimeout(watchdog);
  await chrome?.kill();
  server.close();
  await sleep(500);
  try {
    rmSync(work, { recursive: true, force: true });
  } catch {
    // The browser may still hold its profile; the folder is in the temporary directory.
  }
  console.log(exitCode === 0 ? "DONE" : "FAILED");
  process.exit(exitCode);
}
