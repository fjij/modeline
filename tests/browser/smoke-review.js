// Smoke test of the review app, against a mock of GitHub's API that answers in the page. Nothing here
// reaches GitHub. Run tests/browser/build.sh first. See README.md.
const { PORTS, serveApp, browse, finish } = require('./harness.js');
const github = require('./github-mock.js');

(async () => {
  await serveApp('review');
  const init = "if (!localStorage.getItem('review.token')) localStorage.setItem('review.token', 'test');";
  const failed = await browse(`http://127.0.0.1:${PORTS.review}/`, [`127.0.0.1:${PORTS.review}`], async ({ page, check, w, keys, type, cmd, stored, shown, text, drag, shot, moving, frames }) => {
    const edits = async () => JSON.parse((await stored('review.edits')) || '{}');
    const visible = (id) => page.evaluate((id) => getComputedStyle(document.getElementById(id)).display !== 'none', id);
    await w(1500);
    check('the inbox lists notifications and searches', (await text('bar-summary')) === '4 notifications · 3 from searches', await text('bar-summary'));

    // The command line: commands, subcommands and the key list.
    await keys(':'); await type('fol');
    check(': lists the commands that fit', (await shown('cmd-list'))?.[0]?.includes('fold'), await shown('cmd-list'));
    await type('d ');
    check('a command lists its subcommands', (await shown('cmd-list'))?.some((line) => line.includes('fold open')), await shown('cmd-list'));
    await keys('Escape'); await cmd('help');
    check(':help lists keys', (await shown('cmd-list'))?.some((line) => line.startsWith('gnnext todo')) || (await shown('cmd-list'))?.some((line) => line.includes('down')), await shown('cmd-list'));
    await keys('Escape');

    // The right-click menu.
    await page.mouse.click(400, 118, { button: 'right' }); await w();
    check('the menu offers what fits a PR', (await shown('menu'))?.some((line) => line.startsWith('Approve')), await shown('menu'));
    await keys('Escape');

    // A folder, and a PR dragged into it.
    await keys('j'); await cmd('folder Team'); await w();
    await drag([400, 148], [400, 181]);
    const shelf = JSON.parse(await stored('review.shelves'))['Needs my review'];
    check('a dragged PR goes into the folder', shelf?.folders?.[0]?.prs?.join() === 'o/r#5', shelf);
    await keys('u', 'u'); await w();

    // The inbox's sections as tabs. First what shows, by click and by key, and each tab's own cursor.
    const tab = () => stored('review.tab');
    const sections = async () => (await stored('review.rc')).split('\n').filter((line) => line.startsWith('section ')).map((line) => line.slice(8).replace(/^"?([^"]*?)"? .*/, '$1').split(' ')[0]);
    const typed = () => page.evaluate(() => document.getElementById('cmd').value);
    const opened = async () => { await keys('Enter'); await w(900); const title = await text('bar-title'); await keys('-'); await w(300); return title; };
    const shelves = async () => JSON.parse((await stored('review.shelves')) || '{}');
    await cmd('tabs on'); await w(400);
    await page.mouse.click(280, 66); await w(300);
    check('a click on a tab shows its section', (await tab()) === 'My PRs' && (await opened()) === 'o/r#6', await tab());
    await keys('l'); await w(200);
    check('l shows the next', (await tab()) === 'Notifications', await tab());
    await keys('h', 'h'); await w(200);
    check('h shows the one before', (await tab()) === 'Needs my review', await tab());
    await keys('g', 'T'); await w(200);
    check('gT wraps around to the last', (await tab()) === 'Notifications', await tab());
    await keys('g', 't', 'j'); await w(200);
    check('with no heading, the first row is a PR', (await opened()) === 'o/r#5', await tab());
    await keys('l', 'h'); await w(200);
    check('a tab comes back with its cursor where it was', (await opened()) === 'o/r#5');

    // A search looks through every tab, and shows the one its match is in.
    await keys('/'); await type('Partition'); await keys('Enter'); await w(400);
    check('a search lands in another tab', (await tab()) === 'My PRs' && (await opened()) === 'o/r#6', await tab());
    await keys('/'); await type('uploader'); await keys('Enter'); await w(400);
    check('and wraps around the tabs', (await tab()) === 'Needs my review' && (await opened()) === 'o/r#5', await tab());
    await keys('n'); await w(300);
    check('n stays where the only match is', (await tab()) === 'Needs my review' && (await opened()) === 'o/r#5', await tab());

    // With no heading to drop on, a PR still goes into a folder, and out of it onto its section's tab.
    await keys('g', 'g'); await cmd('folder Team'); await w();
    await drag([400, 145], [400, 176]);
    check('a dragged PR goes into a folder', (await shelves())['Needs my review']?.folders?.[0]?.prs?.join() === 'o/r#5', await shelves());
    await drag([400, 177], [250, 66]);
    check('another section\'s tab refuses it', (await shelves())['Needs my review']?.folders?.[0]?.prs?.join() === 'o/r#5' && (await tab()) === 'Needs my review', await shelves());
    await drag([400, 177], [60, 66]);
    check('its own section\'s tab takes it, first', (await shelves())['Needs my review']?.folders?.[0]?.prs?.length === 0 && (await shelves())['Needs my review']?.loose?.[0] === 'o/r#5', await shelves());
    await shot('review-tabs');

    // Hiding a PR, and the hidden ones as a last tab.
    await keys('g', 'g', 'd', 'd'); await w(300);
    check('dd hides a PR', JSON.parse(await stored('review.hidden')).join() === 'o/r#5', await stored('review.hidden'));
    await cmd('hidden'); await w(300); await keys('g', 'T'); await w(300);
    check('hidden PRs are the last tab', (await tab()) === 'Hidden' && (await opened()) === 'o/r#5', await tab());
    await cmd('hidden'); await w(300);
    check('which goes when they are hidden again', (await tab()) === 'Notifications', await tab());
    await keys('u', 'u', 'u', 'u'); await w(300);

    // The button after the tabs adds a section, and shows it. Its search is edited from the strip.
    await page.mouse.click(541, 66); await w(300);
    check('+ opens the command line on a new section', (await typed()) === 'section ', await typed());
    await type('Extra is:pr label:extra'); await keys('Enter'); await w(1200);
    check('the new section is kept, and shows', (await sections()).join() === 'Needs,My,Notifications,Extra' && (await tab()) === 'Extra', [await sections(), await tab()]);
    await page.mouse.dblclick(1200, 66); await w(300);
    check('a double click on the search edits it', (await typed()) === 'section "Extra" is:pr label:extra', await typed());
    await keys('Escape');
    for (const name of ['Empty', 'Six', 'Seven', 'Eight', 'Nine', 'Ten', 'Eleven', 'Twelve']) await cmd(`section ${name} is:pr label:${name}`);
    await w(1200);
    await cmd('folder Later'); await w(300); await shot('review-tabs-many');
    check('an empty section still takes a folder', (await shelves()).Twelve?.folders?.[0]?.name === 'Later', await shelves());
    await keys('u');
    // The tabs don't fit now: the arrow at their start scrolls them back, to tabs that were out of sight.
    await page.mouse.click(28, 66); await w(300); await page.mouse.click(120, 66); await w(300);
    check('the arrow scrolls to tabs out of sight', !['Twelve', 'Eleven', 'Ten'].includes(await tab()), await tab());
    await keys('g', 't'); await w(200);

    // A tab moves by key and by the mouse, as its line in the config, and a reload keeps the order.
    await page.mouse.click(28, 66); await w(300); await page.mouse.click(28, 66); await w(300); await page.mouse.click(28, 66); await w(300);
    await page.mouse.click(60, 66); await w(300);
    check('scrolled all the way back, the first tab is first', (await tab()) === 'Needs my review', await tab());
    await keys('g', '>'); await w(400);
    check('L moves the tab right', (await sections()).slice(0, 3).join() === 'My,Needs,Notifications' && (await tab()) === 'Needs my review', await sections());
    check('and its section keeps what it found', (await opened()) === 'o/r#1');
    await keys('g', '<'); await w(400);
    await drag([60, 66], [340, 66]);
    check('a dragged tab lands where it is let go', (await sections()).slice(0, 3).join() === 'My,Needs,Notifications', await sections());
    await page.mouse.click(280, 66, { button: 'right' }); await w(300);
    const offered = (await shown('menu')) || [];
    check('a tab\'s menu edits, moves and adds', ['Edit search', 'Move left', 'Move right', 'New section'].every((label) => offered.some((line) => line.startsWith(label))), offered);
    await keys('Escape');
    await page.reload(); await w(1500); await shot('review-tabs-reload');
    check('a reload keeps the order and the tab', (await sections()).slice(0, 3).join() === 'My,Needs,Notifications' && (await tab()) === 'Needs my review', [await sections(), await tab()]);
    // Back to the inbox as it started, for what follows.
    await page.evaluate(() => ['review.rc', 'review.shelves', 'review.hidden', 'review.tab'].forEach((key) => localStorage.removeItem(key)));
    await page.reload(); await w(1500);

    // Text too long for its room goes round while the cursor is on its row, and only then. The fourth
    // search finds a PR with a long name and title; the one before it in its section has neither.
    await cmd('tabs on'); await cmd('section Long is:pr label:long'); await w(1500);
    await page.mouse.move(640, 600); await w(1500);
    check('a row whose text fits is still', !(await moving()) && (await frames()) <= 2, await frames());
    await keys('j'); await w(1500); await shot('review-loop');
    check('a long name and title go round on the cursor row', (await moving()) && (await frames()) > 20, await frames());
    await keys('k'); await w(300);
    check('and stop when the cursor leaves', !(await moving()) && (await frames()) <= 2, await frames());
    await page.mouse.move(640, 145); await w(1500);
    check('the row under the mouse goes round too', await moving());
    await page.mouse.move(640, 600); await w(300);
    await page.evaluate(() => ['review.rc', 'review.tab'].forEach((key) => localStorage.removeItem(key)));
    await page.reload(); await w(1500);

    // A PR: search, a draft in the inline editor, approve, undo and redo.
    await keys('g', 'g', 'j', 'j', 'Enter'); await w(1500);
    check('Enter opens the PR', (await text('bar-title')) === 'o/r#5', await text('bar-title'));
    await keys('/'); await type('hello'); await keys('Enter'); await w();
    check('a search leaves the command line', !(await visible('cmdline')));
    await keys(']', 'c', 'j', 'i'); await w();
    check('i on a diff line opens the editor', await visible('editor'));
    await type('nit: name this'); await keys('Escape'); await w();
    check('the editor leaves a draft', (await edits()).reviews?.['o/r#5']?.drafts?.[0]?.body === 'nit: name this', await edits());
    await cmd('approve looks good');
    check('approve sets the verdict', (await edits()).reviews?.['o/r#5']?.verdict === 'Approve', await edits());
    await keys('u');
    check('u takes it back', (await edits()).reviews?.['o/r#5']?.verdict == null, await edits());
    await page.keyboard.press('Control+r'); await w();
    check('Ctrl+R redoes it', (await edits()).reviews?.['o/r#5']?.verdict === 'Approve', await edits());

    // A reply in a thread on the code, written where it will show.
    await keys('/'); await type('some bold'); await keys('Enter'); await w(); await keys('Escape', 'o'); await w(400);
    check('o on a code comment opens the editor', await visible('editor'));
    await type('Good point.'); await keys('Escape'); await w();
    check('the reply waits in its thread', (await edits()).rewrites?.['repos/o/r/pulls/5/comments/9/replies']?.body === 'Good point.', await edits());

    // The PR's title, changed from the title there is.
    await keys('g', 'g', 'i'); await w(300);
    check('i on the title opens it on the command line', (await page.evaluate(() => document.getElementById('cmd').value)) === 'title Add a hello', await page.evaluate(() => document.getElementById('cmd').value));
    await type(' again'); await keys('Enter'); await w();
    check('the new title waits to be written', (await edits()).rewrites?.['repos/o/r/pulls/5#title']?.body === 'Add a hello again', await edits());

    // The plan, and the write.
    await cmd('w'); await w();
    check('the plan shows its buttons', await visible('plan-buttons'));
    await keys('y'); await w(1000);
    check('the write clears the edits', Object.keys((await edits()).reviews || {}).length + Object.keys((await edits()).rewrites || {}).length === 0, await edits());
    const sent = github.calls.filter((call) => !call.includes('/graphql'));
    const review = sent.filter((call) => call.startsWith('POST /repos/o/r/pulls/5/reviews '));
    check('the review reaches GitHub once', review.length === 1 && review[0].includes('"event":"APPROVE"') && review[0].includes('nit: name this'), sent);
    const reply = sent.filter((call) => call.startsWith('POST /repos/o/r/pulls/5/comments/9/replies '));
    check('the reply reaches its thread once, and nothing else is sent', reply.length === 1 && reply[0].includes('"body":"Good point."') && sent.length === 3, sent);
    const title = sent.filter((call) => call.startsWith('PATCH /repos/o/r/pulls/5 '));
    check('the title reaches the PR', title.length === 1 && title[0].includes('"title":"Add a hello again"'), sent);

    // A theme colours the page's own elements as well as the canvas, and one of its colours can be set.
    const css = (name) => page.evaluate((name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim(), name);
    await cmd('theme gruvbox-dark'); await cmd('color accent #ff8800'); await cmd('color ink #000000'); await w(300);
    check('a theme sets the page\'s colours', (await css('--bg')) === '#282828' && (await css('--command')) === '#ff8800', [await css('--bg'), await css('--command')]);
    check('a colour with no such name is turned down', !(await stored('review.rc')).includes('ink'), await stored('review.rc'));
    await shot('review-theme');

    // The config panel, and the address surviving a reload.
    await cmd('config'); await w();
    check(':config opens the panel', await visible('keymap'));
    await keys('Escape');
    await page.reload(); await w(1500);
    check('a reload comes back to the PR', (await text('bar-title')) === 'o/r#5', await text('bar-title'));
    check('the theme survives a reload', (await css('--bg')) === '#282828' && (await css('--command')) === '#ff8800', await css('--bg'));
  }, { routes: github.routes, init });
  finish(failed);
})();
