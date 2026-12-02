// Smoke test of the site GitHub Pages serves, served here the same way: under /vimui. Run pages/build.sh
// first. The page may reach nothing but the site's own files. See README.md.
const { PORTS, serve, browse, finish } = require('./harness.js');

(async () => {
  await serve(['tests/browser/static.js', 'target/pages', String(PORTS.pages), '/vimui']);
  const site = `http://127.0.0.1:${PORTS.pages}/vimui/`;
  const failed = await browse(site, [`127.0.0.1:${PORTS.pages}`], async ({ page, check, w, text, shot }) => {
    const missing = [];
    page.on('response', (response) => { if (response.status() >= 400) missing.push(response.url()); });
    const links = await page.evaluate(() => [...document.querySelectorAll('a')].map((a) => a.getAttribute('href')));
    check('the front page links to both apps', links.includes('review/?demo') && links.includes('kanban/'), links);

    await page.goto(site + 'kanban/'); await w(1500);
    check('the kanban app draws', await page.evaluate(() => document.querySelector('canvas').width > 0));
    await shot('pages-kanban');

    await page.goto(site + 'review/?demo'); await w(1500);
    check('the review demo lists its sample', (await text('bar-summary')) === '4 notifications · 5 from searches', await text('bar-summary'));
    await shot('pages-review');
    check('every file the pages ask for is there', missing.length === 0, missing);
  });
  finish(failed);
})();
