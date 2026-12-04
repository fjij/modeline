// Smoke test of the site GitHub Pages serves, served here the same way: under /modeline. Run pages/build.sh
// first. The page may reach nothing but the site's own files. See README.md.
const fs = require('node:fs');
const { PORTS, serve, browse, finish } = require('./harness.js');

(async () => {
  await serve(['tests/browser/static.js', 'target/pages', String(PORTS.pages), '/modeline']);
  const site = `http://127.0.0.1:${PORTS.pages}/modeline/`;
  const failed = await browse(site, [`127.0.0.1:${PORTS.pages}`], async ({ page, check, w, keys, cmd, text, shot }) => {
    const missing = [];
    page.on('response', (response) => { if (response.status() >= 400) missing.push(response.url()); });
    const links = await page.evaluate(() => [...document.querySelectorAll('a')].map((a) => a.getAttribute('href')));
    const pictures = () => page.evaluate(() => [...document.querySelectorAll('h1, h2, #bar-mark')].map((mark) => mark.querySelector('svg')?.getAttribute('aria-label')));
    check('the front page shows the three names', (await pictures()).join() === 'modeline,review,kanban', await pictures());
    check('the front page links to both apps', links.includes('review/?demo') && links.includes('kanban/'), links);
    const browser = await page.context().newCDPSession(page);
    check('the front page itself has no manifest', (await browser.send('Page.getAppManifest')).url === '');
    const drawn = { kanban: () => page.evaluate(() => document.querySelector('canvas').width > 0), review: async () => (await text('bar-summary')) === '4 notifications · 5 from searches · demo, with made-up PRs' };

    for (const [app, address] of [['kanban', 'kanban/'], ['review', 'review/?demo']]) {
      await page.context().setOffline(false);
      await page.goto(site + address); await w(1500);
      check(`the ${app} app draws`, await drawn[app](), app === 'review' ? await text('bar-summary') : '');
      check(`the ${app} app's header shows its name`, (await pictures()).join() === app, await pictures());
      await shot(`pages-${app}`);

      // It installs as an app of its own, and its worker keeps only its own files.
      const manifest = await page.evaluate(() => fetch(document.querySelector('link[rel=manifest]').href).then((r) => r.json()));
      check(`the ${app} app's manifest starts it where it's served`, manifest.start_url === '.' && manifest.display === 'standalone' && manifest.icons.length === 3, manifest);
      const scope = await page.evaluate(() => navigator.serviceWorker.ready.then((worker) => worker.scope));
      check(`the ${app} app's worker covers the app alone`, scope === site + app + '/', scope);
      // This browser's own check of whether an app can be installed passes any page, so it isn't asked.
      const read = await browser.send('Page.getAppManifest');
      check(`the browser reads the ${app} app's manifest without complaint`, read.url === site + app + '/manifest.webmanifest' && read.errors.length === 0, read);
      await w(500);
      const kept = await page.evaluate((scope) => caches.open(scope).then((cache) => cache.keys()).then((keys) => keys.map((key) => key.url)), scope);
      check(`the ${app} app's worker keeps its page, script and wasm, and nothing from elsewhere`,
        kept.includes(scope) && kept.some((url) => url.endsWith('.js')) && kept.some((url) => url.endsWith('.wasm')) && kept.every((url) => url.startsWith(scope)), kept);

      // A new build of the page shows on the next load, kept copy or not.
      const index = `target/pages/${app}/index.html`, built = fs.readFileSync(index, 'utf8');
      fs.writeFileSync(index, built.replace('<head>', '<head><meta name="build" content="new">'));
      await page.reload(); await w(1000);
      check(`the ${app} app's worker lets a new build through`, await page.evaluate(() => document.querySelector('meta[name=build]') !== null));
      fs.writeFileSync(index, built);
      await page.reload(); await w(1000);

      await page.context().setOffline(true);
      await page.reload(); await w(1500);
      check(`the ${app} app opens with no network`, await drawn[app]());
    }

    // No offer to show in this browser: the command says so.
    await cmd('install'); await w(300);
    await shot('pages-install');
    check('every file the pages ask for is there', missing.length === 0, missing);
  });
  finish(failed);
})();
