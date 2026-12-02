// What the browser tests share: the servers a test needs, a page that can only reach them, and checks that
// make the script exit non-zero when one fails.
const { spawn } = require('node:child_process');
const path = require('node:path');
const { chromium } = require('playwright-core');

const root = path.resolve(__dirname, '../..');
// The test ports. 8083 and 8084 are a dev server and a proxy that may hold real credentials: never used here.
const PORTS = { jira: 8093, proxy: 8094, review: 8095, fake: 8089, pages: 8096, kanban: 8098 };
const children = [];

// Starts a server of ours and waits for it to say it's up.
function serve(args, env = {}) {
  const child = spawn(process.execPath, args, { cwd: root, env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] });
  children.push(child);
  return new Promise((resolve, reject) => {
    let said = '';
    const hear = (chunk) => { said += chunk; if (/ on |Forwarding/.test(said)) resolve(child); };
    child.stdout.on('data', hear);
    child.stderr.on('data', hear);
    child.on('exit', (code) => reject(new Error(`${args.join(' ')} stopped (${code}): ${said.trim().split('\n').pop()}`)));
  });
}

const stop = () => children.forEach((child) => child.kill());
process.on('exit', stop);

// Serves the test build of `app`, which tests/browser/build.sh makes.
const serveApp = (app) => serve(['tests/browser/static.js', `target/test/dist-${app}`, String(PORTS[app])]);

// Opens a page that can reach only the hosts in `allow` (as "127.0.0.1:port"), and runs `test` on it with
// helpers. `routes` can answer other requests itself. Resolves to how many checks failed.
async function browse(url, allow, test, { routes, init, viewport } = {}) {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || `${process.env.HOME}/.cache/ms-playwright/chromium-1076/chrome-linux/chrome` });
  const context = await browser.newContext({ viewport: viewport || { width: 1280, height: 800 }, permissions: ['clipboard-read', 'clipboard-write'] });
  const page = await context.newPage();
  let failed = 0;
  const check = (what, ok, detail = '') => { if (!ok) failed += 1; console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}${ok || detail === '' ? '' : ` — got ${JSON.stringify(detail)}`}`); };
  page.on('pageerror', (e) => check(`no page error (${e.message})`, false));
  await page.addInitScript(() => { window.open = (url) => { window.opened = url; }; });
  // Counts the frames the page asks for, to tell a page that's drawing from one that's still.
  await page.addInitScript(() => { const ask = window.requestAnimationFrame.bind(window); window.frames_asked = 0; window.requestAnimationFrame = (f) => { window.frames_asked += 1; return ask(f); }; });
  if (init) await page.addInitScript(init);
  // Routes added later are asked first: a test's own answer what they cover, and the rest is let through
  // only to the hosts allowed.
  await page.route('**/*', (route) => (allow.some((host) => route.request().url().startsWith(`http://${host}/`)) ? route.continue() : route.abort()));
  if (routes) await routes(page);
  await page.goto(url);
  const w = (ms = 250) => page.waitForTimeout(ms);
  const keys = async (...ks) => { for (const k of ks) await page.keyboard.press(k); await w(60); };
  const type = (text) => page.keyboard.type(text);
  const cmd = async (line) => { await keys(':'); await type(line); await keys('Enter'); await w(); };
  const stored = (key) => page.evaluate((key) => localStorage.getItem(key), key);
  // What a list in the page shows, as its lines' text, or null when it's closed.
  const shown = (id) => page.evaluate((id) => { const el = document.getElementById(id); return !el.style.display || el.style.display === 'none' ? null : [...el.children].map((c) => c.textContent); }, id);
  const text = (id) => page.evaluate((id) => document.getElementById(id).textContent, id);
  const drag = async (from, to) => { await page.mouse.move(...from); await page.mouse.down(); await w(300); await page.mouse.move((from[0] + to[0]) / 2, (from[1] + to[1]) / 2, { steps: 5 }); await page.mouse.move(...to, { steps: 5 }); await w(250); await page.mouse.up(); await w(400); };
  // Whether what the canvas shows changes over `ms`, and how many frames it asks for meanwhile.
  // The canvas's own pixels, or a picture of it when pictures from elsewhere keep them from being read.
  const drawn = () => page.evaluate(() => document.querySelector('canvas').toDataURL()).catch(async () => (await page.locator('canvas').first().screenshot()).toString('base64'));
  const moving = async (ms = 500) => { const before = await drawn(); await w(ms); return before !== (await drawn()); };
  const frames = async (ms = 1000) => { const before = await page.evaluate(() => window.frames_asked); await w(ms); return (await page.evaluate(() => window.frames_asked)) - before; };
  const shot = (name) => page.screenshot({ path: path.join(root, 'target/test', `${name}.png`) });
  try {
    await test({ page, check, w, keys, type, cmd, stored, shown, text, drag, shot, moving, frames });
  } catch (e) {
    check(`the script ran to its end (${e.message})`, false);
  }
  await browser.close();
  return failed;
}

// Ends the script: non-zero if any check failed.
function finish(failed) {
  stop();
  console.log(failed ? `${failed} checks failed` : 'all checks passed');
  process.exit(failed ? 1 : 0);
}

module.exports = { PORTS, serve, serveApp, browse, finish };
