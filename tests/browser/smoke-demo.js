// Smoke test of the review app's demo (`?demo`): it answers from its own sample, so the page may reach
// nothing but the app's files, and it keeps its storage apart from the real app's. Run tests/browser/build.sh
// first. See README.md.
const { PORTS, serveApp, browse, finish } = require('./harness.js');

(async () => {
  await serveApp('review');
  // What someone who also uses the real app has stored.
  const real = { 'review.rc': 'section "Real" is:pr is:open author:@me\n', 'review.edits': '{"reviews":{"o/r#1":{"verdict":"Approve"}}}', 'review.token': 'real-token' };
  const init = `for (const [key, value] of Object.entries(${JSON.stringify(real)})) if (localStorage.getItem(key) === null) localStorage.setItem(key, value);`;
  const failed = await browse(`http://127.0.0.1:${PORTS.review}/?demo`, [`127.0.0.1:${PORTS.review}`], async ({ page, check, w, keys, type, cmd, stored, text, shot }) => {
    const asked = [];
    page.on('request', (request) => { if (!request.url().startsWith(`http://127.0.0.1:${PORTS.review}/`) && !request.url().startsWith('data:')) asked.push(request.url()); });
    await page.reload(); await w(1500);
    check('the inbox lists the sample', (await text('bar-summary')) === '4 notifications · 5 from searches · demo, with made-up PRs', await text('bar-summary'));
    check('the visitor has a name', (await text('bar-login')) === 'you', await text('bar-login'));
    await shot('demo-inbox');

    // A PR, with its address in the URL beside ?demo.
    await keys('j', 'Enter'); await w(900);
    check('a PR opens', (await text('bar-title')) === 'modeline-demo/greeter#12', await text('bar-title'));
    check('the address keeps ?demo', page.url().endsWith('/?demo#modeline-demo/greeter/pull/12'), page.url());
    await shot('demo-pr');

    // A write goes nowhere, and shows.
    await keys('g', 'g'); await cmd('title Greet in any language'); await cmd('approve'); await w();
    check('edits wait under the demo\'s own keys', JSON.parse(await stored('demo.review.edits')).rewrites?.['repos/modeline-demo/greeter/pulls/12#title']?.body === 'Greet in any language', await stored('demo.review.edits'));
    await cmd('w'); await w(); await keys('y'); await w(1200);
    check('the write clears the edits', Object.keys(JSON.parse(await stored('demo.review.edits')).rewrites || {}).length === 0, await stored('demo.review.edits'));
    await shot('demo-written');
    await keys('-'); await w(600);
    check('the inbox\'s address keeps ?demo', page.url().endsWith('/?demo'), page.url());
    check('a reviewed PR leaves the inbox and the search for PRs to review', (await text('bar-summary')) === '3 notifications · 4 from searches · demo, with made-up PRs', await text('bar-summary'));

    for (const [key, value] of Object.entries(real)) check(`the real app's ${key} is untouched`, (await stored(key)) === value, await stored(key));
    check('the demo stores no token', (await stored('demo.review.token')) === null, await stored('demo.review.token'));
    check('a local server gets no worker', (await page.evaluate(() => navigator.serviceWorker.getRegistrations())).length === 0);
    check('nothing outside the app was asked for', asked.length === 0, asked);
  }, { init });
  finish(failed);
})();
