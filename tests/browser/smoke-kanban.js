// Smoke test of the kanban app. It keeps everything in the browser, so the page may reach nothing but the
// app's files. It starts from what an older build saved: a board, and a keymap from before there was a
// config. Run tests/browser/build.sh first. See README.md.
const fs = require('node:fs');
const path = require('node:path');
const { PORTS, serveApp, browse, finish } = require('./harness.js');

// The bindings the old keymap came with, as it was saved: whole, with your own changes in it.
const CAME_WITH = fs.readFileSync(path.resolve(__dirname, '../../apps/kanban/src/rc.rs'), 'utf8').match(/const OLD_KEYMAP: &str = "([^"]*)"/)[1].split('\n');
const old = {
  'kanban.board': '{"columns":[{"title":"Todo","tasks":[{"title":"Write the plan"},{"title":"Ask for review"}]},{"title":"Doing","tasks":[{"title":"Fix the build"}]}]}',
  // x no longer deletes, and H moves a task left.
  'kanban.keymap': ['" Keymap in vim notation', ...CAME_WITH.filter((line) => line !== 'nmap x delete'), 'map H move_left'].join('\n') + '\n',
};

(async () => {
  await serveApp('kanban');
  const init = `for (const [key, value] of Object.entries(${JSON.stringify(old)})) if (localStorage.getItem('seeded') === null) localStorage.setItem(key, value); localStorage.setItem('seeded', '1');`;
  const failed = await browse(`http://127.0.0.1:${PORTS.kanban}/`, [`127.0.0.1:${PORTS.kanban}`], async ({ page, check, w, keys, type, cmd, stored, shown, text, shot }) => {
    const board = async () => JSON.parse(await stored('kanban.board')).columns.map((column) => column.tasks.map((task) => task.title));
    const tasks = async () => (await board()).flat().length;
    const css = (name) => page.evaluate((name) => document.documentElement.style.getPropertyValue(name), name);
    await w(800);

    // What an older build saved.
    check('the old board shows', (await text('bar-summary')) === '2 columns · 3 tasks', await text('bar-summary'));
    check('and is left as it was saved', (await stored('kanban.board')) === old['kanban.board']);
    const rc = await stored('kanban.rc');
    check('the old keymap\'s changes are carried into the config', rc.includes('\nnunmap x\n') && rc.includes('\nmap H move_left\n') && !rc.includes('edit_keymap'), rc);
    await shot('kanban-board');
    await keys('l', 'l', 'H');
    check('a carried binding works', JSON.stringify(await board()) === JSON.stringify([['Fix the build', 'Write the plan', 'Ask for review'], []]), await board());
    await keys('x');
    check('a carried unbinding works', (await tasks()) === 3);

    // The basics.
    await keys('o'); await type('Tell the team'); await keys('Enter');
    check('o makes a task below', (await board())[0][1] === 'Tell the team', await board());
    await keys('d', 'd');
    check('dd deletes it', (await tasks()) === 3);
    await keys('u');
    check('u brings it back', (await tasks()) === 4);
    check('the header counts', (await text('bar-summary')) === '2 columns · 4 tasks', await text('bar-summary'));
    await keys('i'); await type(' today'); await keys('Escape');
    check('i edits the title under the cursor', (await board())[0][1] === 'Tell the team today', await board());

    // The command line.
    await keys(':'); await w();
    const listed = await shown('cmd-list');
    check(': lists what fits the cursor, then the commands', listed?.[0].endsWith('renameRename…') && listed.some((line) => line.startsWith('theme')) && !listed.some((line) => line.endsWith('downdown')), listed);
    await type('the'); await w();
    check('typing narrows the list', (await shown('cmd-list'))?.[0].startsWith('theme'), await shown('cmd-list'));
    await shot('kanban-cmd');
    await keys('Escape');
    check('Esc closes it', (await shown('cmd-list')) === null);
    await cmd('help');
    const help = await shown('cmd-list');
    check(':help lists keys', help?.some((line) => line.startsWith('jdown')) && help.some((line) => line.startsWith('ddelete') || line.startsWith('dddelete')), help);
    await shot('kanban-help');
    await keys('Escape');
    await cmd('new Buy milk');
    check(':new makes a task with its title', (await board())[0][2] === 'Buy milk', await board());
    await cmd('nope');
    check('the board is as it was after a command that isn\'t one', (await tasks()) === 5);

    // A binding is kept, and works after a reload.
    await cmd('map K move-up');
    check('a map is kept in the config', (await stored('kanban.rc')).includes('\nmap K move-up\n'));
    await page.reload(); await w(800);
    await keys('l', 'j', 'K');
    check('and works after a reload', (await board())[0][0] === 'Tell the team today', await board());

    // A search.
    await keys('/'); await w();
    check('/ asks for a search', (await text('cmd-prompt')) === '/');
    await type('milk'); await keys('Enter'); await keys('d', 'd');
    check('and puts the cursor on what it finds', !(await board()).flat().includes('Buy milk'), await board());
    await keys('u');

    // A theme colours the page and the board.
    const before = [await css('--bg'), await page.evaluate(() => document.querySelector('canvas').toDataURL())];
    await cmd('theme nord'); await w(400);
    const after = [await css('--bg'), await page.evaluate(() => document.querySelector('canvas').toDataURL())];
    check('a theme recolours the page and the board', before[0] !== after[0] && before[1] !== after[1], [before[0], after[0]]);
    await shot('kanban-theme');

    // The menu.
    await page.mouse.click(120, 114, { button: 'right' }); await w();
    const offered = await shown('menu');
    check('a task\'s menu offers what fits it', ['Rename…', 'New task below…', 'Copy', 'Move left', 'Delete'].every((label) => offered?.some((line) => line.startsWith(label))), offered);
    await shot('kanban-menu');
    await page.click('#menu div:has-text("Delete")'); await w();
    check('and its Delete deletes the task', (await tasks()) === 4, await board());
    await page.mouse.click(120, 114, { button: 'right' }); await w();
    check('with something cut, it offers to paste it', (await shown('menu'))?.some((line) => line === 'Paste belowp'), await shown('menu'));
    await keys('Escape');
    check('a key closes the menu', (await shown('menu')) === null);
    await page.mouse.click(1000, 600, { button: 'right' }); await w();
    check('the board\'s menu offers a new column', (await shown('menu'))?.[0].startsWith('New column…'), await shown('menu'));
    await page.click('#menu div:has-text("New column")'); await w();
    await type('Later'); await keys('Enter');
    check('which goes at the end', (await text('bar-summary')).startsWith('3 columns'), await text('bar-summary'));

    // Bigger text: the board and the place a title is typed grow together.
    await cmd('font-size 18'); await w(400);
    check('font-size scales the page', Math.abs(Number(await css('--scale')) - 18 / 14) < 0.001, await css('--scale'));
    await keys('0', 'j', 'c'); await w();
    await shot('kanban-big');
    const box = await page.evaluate(() => { const r = document.getElementById('card-editor').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; });
    // The first card: 20px in and 48px down the board, under the 44px header. Browsers differ on whether an
    // element that's zoomed says where it is before or after the zoom.
    const card = [20, 44 + 48, 256, 36];
    check('the title is typed where the card is', [1, 18 / 14].some((zoom) => box.every((n, i) => Math.abs(n - card[i] * zoom) < 2)), box);
    await keys('Escape');
    await cmd('font-size 14');

    // The config.
    await cmd('config'); await w();
    check(':config opens your config', await page.evaluate(() => document.getElementById('keymap').style.display === 'flex' && document.getElementById('keymap-text').value.includes('map K move-up')));
    await keys('Escape');
    check('Esc closes it', await page.evaluate(() => document.getElementById('keymap').style.display === 'none'));

    // The board goes to a file.
    const [download] = await Promise.all([page.waitForEvent('download'), cmd('export')]);
    const file = JSON.parse(fs.readFileSync(await download.path(), 'utf8'));
    check(':export saves the board and the config', file.app === 'kanban' && file.data.board === (await stored('kanban.board')) && file.data.rc.includes('map K move-up'), Object.keys(file.data));

    // Standard keys.
    await cmd('keys standard');
    const had = await tasks();
    await keys('Delete');
    check('standard keys: Delete deletes', (await tasks()) === had - 1);
    await keys('Control+z');
    check('and Ctrl+Z undoes', (await tasks()) === had);
    await cmd('help');
    check('and :help spells them out', (await shown('cmd-list'))?.some((line) => line.startsWith('Ctrl+Zundo')), await shown('cmd-list'));
    await keys('Escape');
  }, { init });
  finish(failed);
})();
