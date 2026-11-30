// Smoke test of the Jira app, against the fake Jira behind a test proxy. Nothing here reaches real Jira.
// Run tests/browser/build.sh first. See README.md.
const { PORTS, serve, serveApp, browse, finish } = require('./harness.js');

(async () => {
  await serve(['tests/browser/fake-jira.js'], { FAKE_PORT: PORTS.fake });
  await serve(['apps/jira/proxy.mjs'], { JIRA_SITE: `http://127.0.0.1:${PORTS.fake}`, JIRA_EMAIL: 'tester@example.com', JIRA_API_TOKEN: 'fake-token', JIRA_PROXY_PORT: PORTS.proxy, JIRA_PROXY_ORIGINS: `http://127.0.0.1:${PORTS.jira}` });
  await serveApp('jira');
  const hosts = [PORTS.jira, PORTS.proxy, PORTS.fake].map((port) => `127.0.0.1:${port}`);
  // Every page load points the app at the test proxy before it runs.
  const init = `if (!(localStorage.getItem('jira.rc') || '').includes('${PORTS.proxy}')) localStorage.setItem('jira.rc', 'proxy http://127.0.0.1:${PORTS.proxy}\\n');`;
  const failed = await browse(`http://127.0.0.1:${PORTS.jira}/`, hosts, async ({ page, check, w, keys, type, cmd, stored, shown, text, drag, shot, moving, frames }) => {
    const edits = async () => JSON.parse((await stored('jira.edits')) || '{}');
    const views = async () => (await stored('jira.rc')).split('\n').filter((line) => line.startsWith('view ')).map((line) => line.slice(5).replace(/^"?([^"]*?)"? .*/, '$1').split(' ')[0]);
    const writes = async () => (await fetch(`http://127.0.0.1:${PORTS.fake}/__writes`)).json();
    await w(1500);
    check('the header names you', (await text('bar-login')) === 'Tess Tester', await text('bar-login'));

    // The board: a key stages a move, and the header counts it.
    await keys('>');
    check('> stages the next status', (await edits())['DEMO-2']?.status === 'In Progress', await edits());
    check('the header counts what is to write', (await text('bar-summary')).includes('1 to write'), await text('bar-summary'));
    await keys('u');
    check('u undoes it', Object.keys(await edits()).length === 0, await edits());

    // The command line: commands, subcommands, what a command takes, and the key list.
    await keys(':'); await type('fold');
    check(': lists a command and its subcommands', (await shown('cmd-list'))?.some((line) => line.includes('fold open')), await shown('cmd-list'));
    await keys('Escape'); await keys(':'); await type('status ');
    check(':status offers the statuses', (await shown('cmd-list'))?.includes('In Review'), await shown('cmd-list'));
    await keys('Escape'); await cmd('help');
    check(':help lists keys', (await shown('cmd-list'))?.some((line) => line.includes('down')), await shown('cmd-list'));
    await keys('Escape');

    // Drag a card to another column, and to one its workflow doesn't reach.
    await drag([120, 180], [880, 400]);
    check('a dragged card is staged for its new column', (await edits())['DEMO-2']?.status === 'In Review', await edits());
    await keys('u');
    await drag([120, 180], [640, 400]);
    check('a drop the workflow forbids stages nothing', Object.keys(await edits()).length === 0, await edits());

    // Tabs: by key, by name, the strip, and the menu.
    await keys('g', 't'); await w(300);
    check('gt shows the next tab', (await stored('jira.tab')) === 'Triage', await stored('jira.tab'));
    await cmd('tab back'); await w(300);
    check(':tab goes to a view by name', (await stored('jira.tab')) === 'Backlog', await stored('jira.tab'));
    await keys('g', 'g', 'k', 'h'); await w(300);
    check('k then h walks the strip', (await stored('jira.tab')) === 'Triage', await stored('jira.tab'));
    await keys('g', '>'); await w(300);
    check('L moves the tab right', (await views()).join() === 'My,Backlog,Triage', await views());
    await keys('u', 'j'); await w(300);
    await drag([60, 66], [300, 66]);
    check('a dragged tab lands where it is let go', (await views()).join() === 'Triage,My,Backlog', await views());
    await keys('u'); await w(300);
    await page.mouse.click(290, 66, { button: 'right' }); await w(300);
    check('the tab menu offers its layout', (await shown('menu'))?.some((line) => line.includes('Board')), await shown('menu'));
    await keys('Escape');

    // A selection in the list, moved to a sprint by command.
    await cmd('tab backlog'); await w(300);
    await keys('j', 'g', 'g', 'j', 'V', 'j'); await cmd('sprint 6');
    check('a selection of two rows moves to a sprint', (await edits())['DEMO-2']?.sprint?.id === 6 && (await edits())['DEMO-3']?.sprint?.id === 6, await edits());
    await keys('u');

    // An issue: details, a comment in the panel, and the write.
    await keys('g', 'g', 'j', 'Enter'); await w(700);
    check('Enter opens the issue', (await text('bar-title')) === 'DEMO-2', await text('bar-title'));
    await cmd('priority low'); await cmd('assign bo'); await cmd('status in progress');
    // On the title the insert keys edit the summary, so the comment is asked for by name.
    await cmd('comment'); await w(); await type('On it.'); await page.keyboard.press('Control+Enter'); await w();
    check('a comment is drafted', (await edits())['DEMO-2']?.comments?.[0] === 'On it.', await edits());
    await cmd('w'); await w();
    await keys('y'); await w(1500);
    check('the write clears the edits', Object.keys(await edits()).length === 0, await edits());
    const sent = await writes();
    const wanted = ['PUT /rest/api/3/issue/DEMO-2 ', 'PUT /rest/api/3/issue/DEMO-2/assignee ', 'POST /rest/api/3/issue/DEMO-2/transitions ', 'POST /rest/api/3/issue/DEMO-2/comment '];
    check('the calls reach Jira in order', wanted.every((call, k) => sent[k]?.startsWith(call)) && sent.length === 4, sent);

    // What the reviewer found, each checked against the fake. First, a label added in Jira after yours was
    // staged survives your write.
    const fake = (path, body) => fetch(`http://127.0.0.1:${PORTS.fake}${path}`, body ? { method: 'POST', body: JSON.stringify(body) } : undefined).then((r) => r.json());
    await cmd('labels +mine');
    await fake('/__label', { key: 'DEMO-2', label: 'theirs' });
    await cmd('w'); await w(); await keys('y'); await w(1500);
    const labels = (await fake('/__issue?key=DEMO-2')).labels;
    check('a label added in Jira meanwhile survives the write', ['infra', 'uploader', 'theirs', 'mine'].every((label) => labels.includes(label)), labels);
    await keys('-'); await w(300);

    // A refresh that finds a new issue ahead of the cursor leaves the cursor on its issue.
    await cmd('tab backlog'); await w(300);
    await keys('j', '/'); await type('retry with backoff'); await keys('Enter'); await w(300);
    await fake('/__add', { summary: 'Arrived meanwhile', status: 'To Do', who: 'me', extra: { sprints: [4] } });
    await cmd('refresh'); await w(1500);
    await cmd('priority highest');
    check('after a refresh the cursor is on the same issue', Object.keys(await edits()).join() === 'DEMO-3', await edits());
    await keys('u');

    // A drop onto the group of someone only a staged edit knows about assigns to them, not to nobody.
    await cmd('group assignee'); await cmd('layout board'); await w(400);
    await keys('/'); await type('Dashboards load'); await keys('Enter'); await w(300);
    await keys('g', 'a'); await type('dee'); await w(700); await keys('Enter'); await w(300);
    check('an issue is staged for someone Jira looked up', (await edits())['DEMO-6']?.assignee?.name === 'Dee Okoro', await edits());
    await keys('g', 'a'); await type('cy'); await w(700); await keys('Escape'); await w(200);
    // Six columns now: Ana, you, Bo, Dee, Cy, nobody. Dee's is the fourth.
    await drag([100, 180], [745, 400]);
    const dropped = Object.entries(await edits()).filter(([key]) => key !== 'DEMO-6');
    check('a drop on their group assigns to them', dropped.length === 1 && dropped[0][1].assignee?.name === 'Dee Okoro', await edits());
    await cmd('discard'); await cmd('group sprint'); await cmd('layout list'); await w(300);

    // A new issue is an edit like any other. On a board by status it's made in the cursor's column, with
    // what the view's JQL plainly asks for: the one running sprint, and you.
    const news = async () => Object.entries(await edits()).filter(([key]) => key.startsWith('+'));
    const before = (await writes()).length;
    await cmd('tab my'); await w(300);
    await keys('g', 'g', 'l', 'o'); await type('Made on the board'); await keys('Enter'); await w(300);
    let [[temp, made]] = await news();
    check('o makes an issue in the cursor column', made?.new?.summary === 'Made on the board' && made.new.project === 'DEMO' && made.new.kind === 'Task' && made.status === 'In Progress', await edits());
    check('it gets the sprint and the person the view asks for', made?.sprint?.id === 4 && made.assignee?.name === 'Tess Tester', made);
    await shot('new-on-board');
    // Its summary, type and assignee change before it's written.
    await cmd('summary Made on the board, renamed');
    await keys(':'); await type('type '); await w(300);
    const offered = (await shown('cmd-list')) || [];
    check('type offers what the project takes', ['Task', 'Bug', 'Story', 'Incident'].every((type) => offered.includes(type)) && !offered.includes('Sub-task'), offered);
    await type('bug'); await keys('Enter'); await cmd('assign ana');
    [[temp, made]] = await news();
    check('a staged issue takes a summary, a type and an assignee', made?.new.summary === 'Made on the board, renamed' && made.new.kind === 'Bug' && made.assignee?.name === 'Ana Diaz', made);
    // Dragged to another column, undone and redone. Ana's card is the first of the second column.
    await drag([380, 180], [880, 400]);
    check('a dragged new issue is staged for its new column', (await news())[0]?.[1].status === 'In Review', await news());
    await keys('u'); await w(200);
    check('undo puts it back', (await news())[0]?.[1].status === 'In Progress', await news());
    await keys('Control+r'); await w(200);
    check('redo moves it again', (await news())[0]?.[1].status === 'In Review', await news());
    // It opens like any issue, and a reload comes back to it.
    await keys('Enter'); await w(400);
    check('a new issue opens to its own screen', (await text('bar-title')) === 'New issue', await text('bar-title'));
    await cmd('describe'); await w(); await type('Steps:\n\n1. upload\n2. wait'); await page.keyboard.press('Control+Enter'); await w();
    check('its description is written in the panel', (await news())[0]?.[1].new.description === 'Steps:\n\n1. upload\n2. wait', await news());
    await page.reload(); await w(1500);
    check('a reload keeps it, and comes back to it', (await news()).length === 1 && (await text('bar-title')) === 'New issue', [await news(), await text('bar-title')]);
    await shot('new-issue-open');
    // The write makes it, then moves it: the calls after the first are about the key Jira gave.
    await cmd('w'); await w(); await shot('new-plan'); await keys('y'); await w(2000);
    let calls = (await writes()).slice(before);
    const real = JSON.parse(calls[1]?.split(' ').slice(2).join(' ') || '{}').issues?.[0];
    const body = JSON.parse(calls[0]?.split(' ').slice(2).join(' ') || '{}').fields;
    check('the issue is made in one call', calls[0]?.startsWith('POST /rest/api/3/issue {') && body.project.key === 'DEMO' && body.issuetype.name === 'Bug' && body.summary === 'Made on the board, renamed' && body.assignee.id === 'u-ana' && body.description?.content.length === 2, calls[0]);
    check('then its sprint and status, under its real key', /^DEMO-\d+$/.test(real) && calls[1].startsWith('POST /rest/agile/1.0/sprint/4/issue ') && calls[2]?.startsWith(`POST /rest/api/3/issue/${real}/transitions `) && calls.length === 3, calls);
    check('Jira has it as staged', (await fake(`/__issue?key=${real}`))?.status.name === 'In Review', await fake(`/__issue?key=${real}`));
    check('the new mark gives way to the real key', (await news()).length === 0 && (await text('bar-title')) === real, [await edits(), await text('bar-title')]);
    await shot('new-written');
    await keys('-'); await w(300); await shot('new-written-board');

    // A create Jira turns down stays staged, and the rest of its chain is skipped.
    const sofar = (await writes()).length;
    await keys('g', 'g', 'l'); await cmd('new Needs a severity'); await cmd('type incident');
    await cmd('w'); await w(); await keys('y'); await w(1500); await shot('new-failed');
    calls = (await writes()).slice(sofar);
    check('a failed create stays staged, and nothing follows it', (await news()).length === 1 && calls.length === 1 && calls[0].startsWith('POST /rest/api/3/issue {'), [await news(), calls]);
    await keys('Escape'); await w(200);
    await keys('d', 'd'); await w(200);
    check('dd removes a new issue', (await news()).length === 0, await edits());
    await keys('u'); await w(200);
    check('and undo brings it back', (await news()).length === 1, await edits());
    await cmd('discard');

    // The mouse: the + in a column's heading, and the menu of a card.
    await page.mouse.move(1000, 118); await w(200); await shot('new-hover');
    check('the + shows a pointer', (await page.evaluate(() => document.querySelector('canvas').style.cursor)) === 'pointer');
    await page.mouse.click(1000, 118); await w(200); await type('From the plus'); await keys('Enter'); await w(300);
    check('the + of a column makes an issue there', (await news()).length === 1 && (await news())[0][1].status === 'In Review' && (await news())[0][1].new.summary === 'From the plus', await news());
    await page.mouse.click(380, 180, { button: 'right' }); await w(300);
    check('a card\'s menu offers a new issue', (await shown('menu'))?.some((line) => line.includes('New issue')), await shown('menu'));
    await keys('Escape'); await cmd('discard');

    // In a sprint's group it goes to that sprint, and in a person's group to them.
    await cmd('tab backlog'); await w(300);
    await keys('/'); await type('Partition the events'); await keys('Enter'); await w(300);
    await cmd('new Made in a sprint');
    check('made in a sprint group, it is in that sprint', (await news())[0]?.[1].sprint?.id === 5 && (await news())[0][1].status === null, await news());
    await cmd('discard'); await cmd('group assignee'); await w(300);
    await keys('/'); await type('Tidy the alert'); await keys('Enter'); await w(300);
    await cmd('new Made for someone');
    check('made in a person\'s group, it is theirs', (await news())[0]?.[1].assignee?.name === 'Cy Park', await news());
    await cmd('discard'); await cmd('group sprint'); await w(300);

    // The default "Triage" tab asks for a label, so the issue gets it.
    await cmd('tab triage'); await w(300);
    await keys('g', 'g', 'j'); await cmd('new Needs triage'); await shot('new-triage');
    check('a view by label gives the label', (await news())[0]?.[1].labels?.add?.join() === 'triage', await news());
    await cmd('discard');

    // An empty view says its project in its JQL. One that doesn't stages nothing.
    await cmd('view Empty project = EMPTY ORDER BY rank'); await w(1200);
    await cmd('tab empty'); await w(300);
    await cmd('new First of its project'); await shot('new-in-empty');
    check('an empty view\'s JQL gives the project', (await news())[0]?.[1].new.project === 'EMPTY', await news());
    await cmd('w'); await w(); await keys('y'); await w(1500);
    check('and Jira makes it there', (await writes()).pop().includes('"project":{"key":"EMPTY"}') && (await news()).length === 0, [await edits(), (await writes()).pop()]);
    await shot('new-in-empty-written');
    await cmd('view Nowhere labels = nothing-has-this'); await w(1200);
    await cmd('tab nowhere'); await w(300);
    await cmd('new Has no project'); await shot('new-no-project');
    check('with no project known, nothing is staged', (await news()).length === 0, await edits());
    await cmd('project demo'); await cmd('new Has a project now');
    check('the config names a project to fall back on', (await news())[0]?.[1].new.project === 'DEMO', await news());
    await cmd('discard'); await cmd('tab backlog'); await w(300);

    // Undo after saving the config in its panel steps back one change, not past the panel.
    await cmd('config'); await w();
    await page.keyboard.press('Control+End'); await type('\nview Extra project = DEMO\n'); await page.keyboard.press('Control+Enter'); await w(800);
    await cmd('group none'); await keys('u'); await w(300);
    check('undo keeps what the panel saved', (await stored('jira.rc')).includes('view Extra project = DEMO'), await stored('jira.rc'));
    await keys('u'); await w(300);
    check('and one more undo takes the panel save back', !(await stored('jira.rc')).includes('view Extra'), await stored('jira.rc'));
    // What you write goes to Jira in its own rich format, not as markdown's characters.
    const panel = () => page.evaluate(() => document.getElementById('keymap-text').value);
    const typed = () => page.evaluate(() => document.getElementById('cmd').value);
    const panelSays = () => page.evaluate(() => document.getElementById('keymap-error').textContent);
    const go = async (words) => { await keys('/'); await type(words); await keys('Enter'); await w(1500); };
    const write = async () => { await cmd('w'); await w(); await keys('y'); await w(1500); };
    const has = () => fake('/__issue?key=DEMO-2');
    const staged = async () => (await edits())['DEMO-2'] || {};
    await cmd('refresh DEMO-2'); await w(1200);
    await cmd('comment'); await w();
    await page.keyboard.insertText('**Bold** move\n\n- one\n- two\n\n```js\nlet x = 1;\n```\n\nSee [the docs](https://example.com/docs)'); await page.keyboard.press('Control+Enter'); await w();
    await write();
    const sentComment = (await has()).comment.comments.at(-1).body.content;
    check('a comment reaches Jira as rich text', sentComment.map((node) => node.type).join() === 'paragraph,bulletList,codeBlock,paragraph' && sentComment[0].content[0].marks[0].type === 'strong' && sentComment[2].attrs.language === 'js' && sentComment[3].content[1].marks[0].attrs.href === 'https://example.com/docs', sentComment);

    // A description is edited as markdown. What markdown can't say is kept behind a link, and an edit that
    // would drop it is turned down.
    await go('Uploads over'); await keys('i'); await w();
    check('i on the description opens it as markdown', (await panel()).includes('[@Bo Chen](adf:') && (await panel()).includes('[attachment](adf:') && (await panel()).startsWith('## Why'), await panel());
    await page.keyboard.press('Control+a'); await page.keyboard.insertText('All gone'); await page.keyboard.press('Control+Enter'); await w();
    check('an edit that would drop a mention is turned down', (await panelSays()).includes('This would drop') && (await staged()).description == null, await panelSays());
    await keys('Escape'); await keys('i'); await w();
    await page.keyboard.press('Control+Home'); await page.keyboard.insertText('Edited *first* line.\n\n'); await page.keyboard.press('Control+Enter'); await w();
    check('an edited description is staged', (await staged()).description?.markdown.startsWith('Edited *first* line.'), await staged());
    await shot('jira-description-staged');
    await write();
    const sentDoc = JSON.stringify((await has()).description);
    check('the edit keeps the mention, the status, the attachment and the panel', (await has()).description.content[0].content[1].marks[0].type === 'em' && ['"id":"u-bo"', 'AT RISK', '"id":"m-1"', '"panelType":"info"', '"title":"Logs"', 'inlineCard'].every((kept) => sentDoc.includes(kept)), sentDoc);

    // The summary and the details are edited from their rows, and any field by :set.
    await keys('g', 'g', 'i'); await w(200);
    check('i on the title edits the summary', (await typed()) === 'summary Uploads over 2 GB time out', await typed());
    await type(' (large)'); await keys('Enter'); await w(200);
    await go('Due date'); await keys('i'); await w(200);
    check('i on a detail asks for its value', (await typed()) === 'set due-date ', await typed());
    await type('2026-12-01'); await keys('Enter'); await w(200);
    await go('Story points'); await keys('Enter'); await w(200);
    check('Enter on a detail asks too, with what it holds', (await typed()) === 'set story-point-estimate 5', await typed());
    await keys('Backspace'); await type('8'); await keys('Enter'); await w(200);
    await keys(':'); await type('set te'); await w(200);
    check(':set offers the fields that can be set', (await shown('cmd-list'))?.some((line) => line.startsWith('team')), await shown('cmd-list'));
    await type('am '); await w(200);
    const allowed = (await shown('cmd-list')) || [];
    check('and the values a field allows', ['Platform', 'Ingest', 'Tooling'].every((team) => allowed.includes(team)), allowed);
    await type('ing'); await keys('Enter'); await w(200);
    await cmd('set reporter bo'); await cmd('set reviewers ana, cy'); await cmd('set start 2026-12-01 09:30'); await cmd('set tags alpha beta'); await cmd('set due-date tomorrow');
    let fields = (await staged()).fields || {};
    check('fields of each kind are staged', (await staged()).summary === 'Uploads over 2 GB time out (large)' && fields.duedate?.to.Text === '2026-12-01' && fields.customfield_10016?.to.Number === 8 && fields.customfield_10030?.to.One.name === 'Ingest' && fields.reporter?.to.One.id === 'u-bo' && fields.customfield_10031?.to.Many.map((who) => who.id).join() === 'u-ana,u-cy' && /^2026-12-01T09:30:00\.000[+-]\d{4}$/.test(fields.customfield_10036?.to.Text) && fields.customfield_10034?.to.Words.join() === 'alpha,beta', await staged());
    await keys('u'); await w(200);
    check('undo takes the last one back', (await staged()).fields.customfield_10034 == null, await staged());
    await page.keyboard.press('Control+r'); await w(200);
    check('and redo sets it again', (await staged()).fields.customfield_10034?.to.Words.length === 2, await staged());
    await shot('jira-fields-staged');
    await cmd('w'); await w(); await shot('jira-fields-plan'); await keys('y'); await w(1500);
    const put = JSON.parse((await writes()).filter((call) => call.startsWith('PUT /rest/api/3/issue/DEMO-2 ')).pop().split(' ').slice(2).join(' ')).fields;
    check('one call sets them all, as Jira takes each', put.summary.endsWith('(large)') && put.duedate === '2026-12-01' && put.customfield_10016 === 8 && put.customfield_10030.id === '502' && put.reporter.accountId === 'u-bo' && put.customfield_10031.length === 2 && put.customfield_10034.length === 2, put);
    check('and the edits are gone once written', Object.keys(await staged()).length === 0 && (await has()).reporter.displayName === 'Bo Chen', await staged());

    // A field Jira won't take stays staged.
    await cmd('set locked changed'); await write(); await keys('Escape');
    check('a refused field stays staged', (await staged()).fields?.customfield_10035?.to.Text === 'changed' && (await has()).customfield_10035 === 'as made', await staged());
    await cmd('discard');

    // A comment of yours is edited where it shows, and deleted with dd. Someone else's is neither.
    await go('I will take'); await keys('i'); await w();
    check('i on your comment opens it', (await panel()) === 'I will take this one.', await panel());
    await page.keyboard.press('Control+End'); await page.keyboard.insertText(' **Soon.**'); await page.keyboard.press('Control+Enter'); await w();
    await write();
    const mine = (await has()).comment.comments.find((c) => c.body.content[0].content[0].text.startsWith('I will take'));
    check('an edited comment reaches Jira', mine?.body.content[0].content[1]?.marks[0].type === 'strong', mine);
    await go('I can reproduce'); await keys('d', 'd'); await w(200);
    check('someone else\'s comment is not yours to delete', Object.keys(await staged()).length === 0, await staged());
    await go('I will take'); await keys('d', 'd'); await w(200);
    check('dd stages your comment to go', (await staged()).deleted?.length === 1, await staged());
    await write();
    check('and Jira deletes it', !(await has()).comment.comments.some((c) => JSON.stringify(c.body).includes('I will take')), (await has()).comment.comments.length);
    await keys('-'); await w(300);

    // Text too long for its room goes round while the cursor is on its row, and only then.
    await fake('/__add', { summary: 'Teach the uploader to retry with backoff, ' + 'and to say why it gave up, '.repeat(8) + 'at last', status: 'To Do', who: 'me', extra: { sprints: [4] } });
    await cmd('refresh'); await w(1500); await cmd('tab my'); await w(300);
    await page.mouse.move(640, 700); await go('Arrived meanwhile');
    check('a card whose text fits is still', !(await moving()) && (await frames()) <= 2, await frames());
    await go('Teach the uploader'); await shot('jira-loop-card');
    check('a long summary goes round on the cursor card', (await moving()) && (await frames()) > 20, await frames());
    await cmd('layout list'); await w(1500); await shot('jira-loop-row');
    check('and on the cursor row of a list', await moving());
    await go('Arrived meanwhile');
    check('and stops when the cursor leaves', !(await moving()) && (await frames()) <= 2, await frames());
    await cmd('layout board'); await w(300);
    await cmd('tab my'); await keys('j'); await keys('Enter'); await w(700);

    // A theme colours the page's own elements as well as the canvas, and one of its colours can be set.
    const css = (name) => page.evaluate((name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim(), name);
    await cmd('theme gruvbox-dark'); await cmd('color accent #ff8800'); await cmd('color ink #000000'); await w(300);
    check('a theme sets the page\'s colours', (await css('--bg')) === '#282828' && (await css('--command')) === '#ff8800', [await css('--bg'), await css('--command')]);
    check('a colour with no such name is turned down', !(await stored('jira.rc')).includes('ink'), await stored('jira.rc'));
    await shot('jira-theme');

    // The config panel, and the address surviving a reload.
    await cmd('config'); await w();
    check(':config opens the panel', await page.evaluate(() => document.getElementById('keymap').style.display === 'flex'));
    await keys('Escape');
    const open = await text('bar-title');
    await page.reload(); await w(1200);
    check('a reload comes back to the issue', /^DEMO-\d+$/.test(open) && (await text('bar-title')) === open, await text('bar-title'));
    check('the theme survives a reload', (await css('--bg')) === '#282828' && (await css('--command')) === '#ff8800', await css('--bg'));
  }, { init });
  finish(failed);
})();
