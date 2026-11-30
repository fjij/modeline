// A fake Jira Cloud for tests: an in-memory site that answers the REST v3 calls the app makes.
// It checks the proxy's Authorization header and records every write. Nothing here talks to real Jira.
const http = require('node:http');
const port = Number(process.env.FAKE_PORT || 8089);
const site = `http://127.0.0.1:${port}`;
const expected = 'Basic ' + Buffer.from('tester@example.com:fake-token').toString('base64');
const ago = (m) => new Date(Date.now() - m * 60000).toISOString().replace('Z', '+0000');
const user = (id, name) => ({ accountId: id, displayName: name, avatarUrls: { '48x48': `${site}/avatar/${id}.svg` } });
const people = { me: user('u-me', 'Tess Tester'), ana: user('u-ana', 'Ana Diaz'), bo: user('u-bo', 'Bo Chen'), cy: user('u-cy', 'Cy Park') };
// The workflow, in its own order. No issue starts out Blocked, and only In Progress leads there.
const statuses = { 'To Do': 'new', 'In Progress': 'indeterminate', 'Blocked': 'indeterminate', 'In Review': 'indeterminate', 'Done': 'done' };
const SPRINT = 'customfield_10020', POINTS = 'customfield_10016';
const sprints = [{ id: 3, name: 'Sprint 3', state: 'closed' }, { id: 4, name: 'Sprint 4', state: 'active' }, { id: 5, name: 'Sprint 5', state: 'future' }, { id: 6, name: 'Sprint 6', state: 'future' }].map((s) => ({ ...s, boardId: 7, originBoardId: 7 }));
const inSprints = (...ids) => ids.map((id) => sprints.find((s) => s.id === id));
const status = (name) => ({ name, statusCategory: { key: statuses[name] } });
const p = (...content) => ({ type: 'paragraph', content });
const t = (text, ...marks) => ({ type: 'text', text, ...(marks.length ? { marks: marks.map((m) => (typeof m === 'string' ? { type: m } : m)) } : {}) });
const doc = (...content) => ({ type: 'doc', version: 1, content });
const li = (...content) => ({ type: 'listItem', content });
const description = doc(
  { type: 'heading', attrs: { level: 2 }, content: [t('Why')] },
  p(t('Uploads over '), t('2 GB', 'strong'), t(' fail with a '), t('timeout', 'code'), t('. See '), t('the runbook', { type: 'link', attrs: { href: 'https://example.com/runbook' } }), t(' and '), { type: 'inlineCard', attrs: { url: `${site}/browse/DEMO-3` } }, t('.')),
  { type: 'bulletList', content: [li(p(t('retry with backoff'))), li(p(t('raise the limit')), { type: 'orderedList', content: [li(p(t('in staging')))] })] },
  { type: 'codeBlock', attrs: { language: 'python' }, content: [t('def upload(path):\n    return retry(send, path)')] },
  { type: 'table', content: [
    { type: 'tableRow', content: [{ type: 'tableHeader', content: [p(t('Size'))] }, { type: 'tableHeader', content: [p(t('Result'))] }] },
    { type: 'tableRow', content: [{ type: 'tableCell', content: [p(t('1 GB'))] }, { type: 'tableCell', content: [p(t('ok'))] }] }] },
  { type: 'expand', attrs: { title: 'Logs' }, content: [p(t('timeout after 30s'))] },
  { type: 'panel', attrs: { panelType: 'info' }, content: [p(t('Owned by '), { type: 'mention', attrs: { id: 'u-ana', text: '@Ana Diaz' } })] },
  // What markdown can't say, among text that can be edited: a mention, a status, and an attachment.
  p(t('Ask '), { type: 'mention', attrs: { id: 'u-bo', text: '@Bo Chen' } }, t(' while it is '), { type: 'status', attrs: { text: 'AT RISK', color: 'red', localId: 's-1' } }, t('.')),
  { type: 'mediaSingle', attrs: { layout: 'center' }, content: [{ type: 'media', attrs: { id: 'm-1', type: 'file', collection: 'jira-10002-field-description' } }] },
);
let n = 0;
const issue = (summary, st, who, extra = {}) => { n += 1; return { key: `DEMO-${n}`, id: String(10000 + n), fields: {
  summary, status: status(st), assignee: who ? people[who] : null, reporter: extra.reporter ? people[extra.reporter] : people.ana,
  issuetype: { name: extra.type || 'Task' }, priority: { name: extra.priority || 'Medium' }, labels: extra.labels || [], components: (extra.components || []).map((name) => ({ name })),
  fixVersions: (extra.versions || []).map((name) => ({ name })), parent: extra.parent ? { key: extra.parent, fields: { summary: 'Reliable uploads' } } : undefined,
  [SPRINT]: extra.sprints ? inSprints(...extra.sprints) : null, [POINTS]: extra.points ?? null,
  duedate: null, [TEAM]: n === 2 ? teams[0] : null, [REVIEWERS]: null, [NOTES]: null, [TAGS]: null, [LOCKED]: 'as made', [START]: null,
  created: ago(60 * 24 * (20 - n)), updated: ago(30 * n * n), description: extra.description === undefined ? description : extra.description,
  comment: { comments: extra.comments || [] } } }; };
let comments = 0;
const comment = (who, text, m) => ({ id: String(20000 + (comments += 1)), author: people[who], created: ago(m), body: doc(p(t(text))) });
// The fields the app doesn't know by name, of one kind each, and what the edit screen allows for them.
const TEAM = 'customfield_10030', REVIEWERS = 'customfield_10031', NOTES = 'customfield_10033', TAGS = 'customfield_10034', LOCKED = 'customfield_10035', START = 'customfield_10036';
const teams = [{ id: '501', value: 'Platform' }, { id: '502', value: 'Ingest' }, { id: '503', value: 'Tooling' }];
const custom = (type) => `com.atlassian.jira.plugin.system.customfieldtypes:${type}`;
const field = (name, schema, more = {}) => ({ required: false, name, key: name, operations: ['set'], schema, ...more });
const editable = {
  summary: field('Summary', { type: 'string', system: 'summary' }),
  description: field('Description', { type: 'string', system: 'description' }),
  issuetype: field('Issue Type', { type: 'issuetype', system: 'issuetype' }, { allowedValues: [{ id: '1', name: 'Task' }, { id: '2', name: 'Bug' }, { id: '3', name: 'Story' }] }),
  reporter: field('Reporter', { type: 'user', system: 'reporter' }),
  parent: field('Parent', { type: 'issuelink', system: 'parent' }),
  duedate: field('Due date', { type: 'date', system: 'duedate' }),
  labels: field('Labels', { type: 'array', items: 'string', system: 'labels' }, { operations: ['add', 'set', 'remove'] }),
  [POINTS]: field('Story point estimate', { type: 'number', custom: 'com.pyxis.greenhopper.jira:jsw-story-points', customId: 10016 }),
  [TEAM]: field('Team', { type: 'option', custom: custom('select'), customId: 10030 }, { allowedValues: teams }),
  [REVIEWERS]: field('Reviewers', { type: 'array', items: 'user', custom: custom('multiuserpicker'), customId: 10031 }),
  [NOTES]: field('Release notes', { type: 'string', custom: custom('textarea'), customId: 10033 }),
  [TAGS]: field('Tags', { type: 'array', items: 'string', custom: custom('labels'), customId: 10034 }),
  [LOCKED]: field('Locked', { type: 'string', custom: custom('textfield'), customId: 10035 }),
  [START]: field('Start', { type: 'datetime', custom: custom('datetime'), customId: 10036 }),
  attachment: field('Attachment', { type: 'array', items: 'attachment', system: 'attachment' }),
};
const issues = [
  issue('Reliable uploads', 'In Progress', 'ana', { type: 'Epic', priority: 'High' }),
  issue('Uploads over 2 GB time out', 'To Do', 'me', { type: 'Bug', priority: 'High', labels: ['infra', 'uploader'], components: ['Uploader'], versions: ['1.2'], parent: 'DEMO-1', sprints: [3, 4], points: 5, comments: [comment('bo', 'I can reproduce this on staging.', 300), comment('ana', 'Raising the limit is the quick fix.', 120), comment('me', 'I will take this one.', 60)] }),
  issue('Add a retry with backoff to the uploader', 'In Progress', 'me', { labels: ['uploader'], parent: 'DEMO-1', sprints: [4], points: 3 }),
  issue('Write the runbook for stuck uploads', 'In Review', 'me', { reporter: 'me', labels: ['docs'], description: null, sprints: [4] }),
  issue('Partition the events table by day', 'To Do', 'bo', { reporter: 'me', priority: 'Low', components: ['Warehouse'], sprints: [5], labels: ['triage'] }),
  issue('Dashboards load slowly on Mondays', 'To Do', null, { type: 'Bug', reporter: 'me', labels: ['triage'] }),
  issue('Rotate the ingest service keys', 'Done', 'me', { priority: 'Highest', labels: ['security'], sprints: [4] }),
  issue('Tidy the alert thresholds', 'In Progress', 'cy', { reporter: 'me', labels: ['infra'], sprints: [4] }),
  issue('Document the on-call handoff', 'To Do', 'me', { labels: ['docs', 'triage'], sprints: [3] }),
  issue('Upgrade the scheduler', 'Done', 'ana', { reporter: 'me', versions: ['1.1'] }),
  issue('Alert when the queue backs up', 'To Do', 'ana', { sprints: [5], points: 2 }),
];
// What a project's issues can be. An Incident needs a field the app doesn't know, and a Sub-task isn't offered.
const types = ['Task', 'Bug', 'Story', 'Incident'];
const projects = ['DEMO', 'EMPTY'];
const open = (i) => (i.fields[SPRINT] || []).find((s) => s.state !== 'closed');
const writes = [];
const shape = (i, fields) => ({ key: i.key, id: i.id, self: `${site}/rest/api/3/issue/${i.id}`, fields: fields && !fields.includes('*all') ? Object.fromEntries(fields.filter((f) => f in i.fields).map((f) => [f, i.fields[f]])) : i.fields });
// A crude JQL: enough to tell the views apart.
const search = (jql) => issues.filter((i) => {
  if (/syntax error/.test(jql)) throw new Error('bad jql');
  if (/assignee = currentUser\(\)/.test(jql) && i.fields.assignee?.accountId !== 'u-me') return false;
  if (/reporter = currentUser\(\)/.test(jql) && i.fields.reporter?.accountId !== 'u-me') return false;
  if (/resolution = Unresolved|statusCategory != Done/.test(jql) && i.fields.status.name === 'Done') return false;
  if (/sprint in openSprints\(\)/.test(jql) && open(i)?.state !== 'active') return false;
  const project = jql.match(/project = (\w+)/);
  if (project && !i.key.startsWith(project[1] + '-')) return false;
  const label = jql.match(/labels = ([\w-]+)/);
  if (label && !i.fields.labels.includes(label[1])) return false;
  return true;
});
const server = http.createServer(async (req, res) => {
  const chunks = []; for await (const c of req) chunks.push(c);
  const raw = Buffer.concat(chunks).toString(); const body = raw ? JSON.parse(raw) : null;
  const url = new URL(req.url, site); const path = url.pathname;
  const json = (value, code = 200) => { res.writeHead(code, { 'content-type': 'application/json' }); res.end(value === undefined ? '' : JSON.stringify(value)); };
  if (path.startsWith('/avatar/')) { const c = { 'u-me': '#16a085', 'u-ana': '#e67e22', 'u-bo': '#2980b9', 'u-cy': '#8e44ad' }[path.split('/')[2].replace('.svg', '')] || '#999';
    res.writeHead(200, { 'content-type': 'image/svg+xml', 'access-control-allow-origin': '*' }); return res.end(`<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><rect width="48" height="48" fill="${c}"/><circle cx="24" cy="19" r="9" fill="#fff"/></svg>`); }
  if (path === '/__writes') return json(writes);
  // For tests: what an issue's fields are now, and changes made behind the app's back, as someone else would.
  if (path === '/__issue') return json(issues.find((i) => i.key === url.searchParams.get('key'))?.fields);
  if (path === '/__add') { issues.unshift(issue(body.summary, body.status, body.who, body.extra || {})); return json(issues[0].key); }
  if (path === '/__label') { issues.find((i) => i.key === body.key).fields.labels.push(body.label); return json(true); }
  if (path === '/__seen') return json(seen);
  seen.push(`${req.method} ${path}`);
  if (req.headers.authorization !== expected) return json({ errorMessages: ['You are not authenticated.'] }, 401);
  if (process.env.FAKE_DELAY) await new Promise((done) => setTimeout(done, Number(process.env.FAKE_DELAY)));
  if (req.method !== 'GET' && path !== '/rest/api/3/search/jql') writes.push(`${req.method} ${path} ${raw}`);
  if (path === '/rest/api/3/myself') return json(people.me);
  if (path === '/rest/api/3/field') return json([{ id: 'summary', name: 'Summary', schema: { system: 'summary', type: 'string' } },
    { id: SPRINT, name: 'Sprint', schema: { custom: 'com.pyxis.greenhopper.jira:gh-sprint', type: 'array' } },
    { id: 'customfield_10026', name: 'Story Points', schema: { custom: 'com.atlassian.jira.plugin.system.customfieldtypes:float', type: 'number' } },
    { id: POINTS, name: 'Story point estimate', schema: { custom: 'com.pyxis.greenhopper.jira:jsw-story-points', type: 'number' } }]);
  const meta = path.match(/^\/rest\/api\/3\/issue\/createmeta\/(\w+)\/issuetypes$/);
  if (meta) return projects.includes(meta[1]) ? json({ issueTypes: [...types, 'Sub-task'].map((name) => ({ name, subtask: name === 'Sub-task' })), isLast: true }) : json({ errorMessages: ['No project could be found with that key.'] }, 404);
  // Making an issue: it starts in To Do, in no sprint, reported by you.
  if (path === '/rest/api/3/issue' && req.method === 'POST') {
    const set = body.fields || {}; const errors = {};
    if (!projects.includes(set.project?.key)) errors.project = 'Specify a valid project ID or key';
    if (!types.includes(set.issuetype?.name)) errors.issuetype = 'Specify a valid issue type';
    if (!set.summary) errors.summary = 'You must specify a summary of the issue.';
    if (set.issuetype?.name === 'Incident') errors.customfield_10050 = 'Severity is required.';
    if (Object.keys(errors).length) return json({ errorMessages: [], errors }, 400);
    n += 1;
    const made = { key: `${set.project.key}-${n}`, id: String(10000 + n), fields: { summary: set.summary, status: status('To Do'), assignee: set.assignee?.id ? Object.values(people).find((u) => u.accountId === set.assignee.id) : null, reporter: people.me,
      issuetype: { name: set.issuetype.name }, priority: { name: set.priority?.name || 'Medium' }, labels: set.labels || [], components: set.components || [], fixVersions: set.fixVersions || [], [SPRINT]: null, [POINTS]: null,
      created: ago(0), updated: ago(0), description: set.description ?? null, comment: { comments: [] } } };
    issues.unshift(made);
    return json({ id: made.id, key: made.key, self: `${site}/rest/api/3/issue/${made.id}` }, 201);
  }
  if (/^\/rest\/api\/3\/project\/(DEMO|EMPTY)\/statuses$/.test(path)) return json(['Task', 'Bug'].map((name) => ({ name, statuses: Object.keys(statuses).map(status) })));
  if (path === '/rest/agile/1.0/board/7/sprint') return json({ isLast: true, values: sprints.filter((s) => (url.searchParams.get('state') || '').split(',').includes(s.state)) });
  // Moving to a sprint, or out of any: a closed sprint stays in the issue's history.
  const moved = path.match(/^\/rest\/agile\/1\.0\/(?:sprint\/(\d+)|backlog)\/issue$/);
  if (moved && req.method === 'POST') {
    const to = moved[1] ? sprints.find((s) => s.id === Number(moved[1])) : null;
    if (moved[1] && (!to || to.state === 'closed')) return json({ errorMessages: ['Sprint does not exist or is closed.'] }, 400);
    for (const key of body.issues) { const f = issues.find((i) => i.key === key).fields; f[SPRINT] = [...(f[SPRINT] || []).filter((s) => s.state === 'closed'), ...(to ? [to] : [])]; }
    return json(undefined, 204);
  }
  if (path === '/rest/api/3/priority/search') return json({ values: ['Highest', 'High', 'Medium', 'Low', 'Lowest'].map((name) => ({ name })), isLast: true });
  if (path === '/rest/api/3/search') return json({ errorMessages: ['The requested API has been removed. Please migrate to the /rest/api/3/search/jql API.'] }, 410);
  if (path === '/rest/api/3/search/jql' && req.method === 'POST') {
    let found; try { found = search(body.jql); } catch { return json({ errorMessages: ["Error in the JQL Query: Expecting operator but got 'error'."] }, 400); }
    // Small pages, to make the app follow nextPageToken.
    const size = Math.min(body.maxResults || 50, 4); const from = Number(body.nextPageToken || 0);
    const page = found.slice(from, from + size); const last = from + size >= found.length;
    return json({ issues: page.map((i) => shape(i, body.fields)), isLast: last, ...(last ? {} : { nextPageToken: String(from + size) }) });
  }
  if (path === '/rest/api/3/user/assignable/search') { const q = (url.searchParams.get('query') || '').toLowerCase();
    return json([...Object.values(people), user('u-dee', 'Dee Okoro')].filter((u) => u.displayName.toLowerCase().includes(q))); }
  const m = path.match(/^\/rest\/api\/3\/issue\/([A-Z]+-\d+)(\/\w+)?(?:\/(\w+))?$/);
  const found = m && issues.find((i) => i.key === m[1]);
  if (!m || !found) return json({ errorMessages: ['Issue does not exist or you do not have permission to see it.'] }, 404);
  const f = found.fields;
  // From Done, the only way is back to To Do.
  const ways = Object.keys(statuses).filter((name) => name !== f.status.name && (f.status.name !== 'Done' || name === 'To Do') && (name !== 'Blocked' || f.status.name === 'In Progress'));
  const touch = () => { f.updated = ago(0); };
  if (!m[2] && req.method === 'GET') return json(shape(found, (url.searchParams.get('fields') || '').split(',')));
  if (!m[2] && req.method === 'PUT') {
    const set = body.fields || {};
    if (set.priority && !['Highest', 'High', 'Medium', 'Low', 'Lowest'].includes(set.priority.name)) return json({ errorMessages: [], errors: { priority: 'The priority selected is invalid.' } }, 400);
    if (set.components?.some((c) => !['Uploader', 'Warehouse', 'Platform'].includes(c.name))) return json({ errorMessages: [], errors: { components: 'Component name is not valid.' } }, 400);
    if (LOCKED in set) return json({ errorMessages: [], errors: { [LOCKED]: 'Locked can only be set by an admin.' } }, 400);
    if (set.duedate && !/^\d{4}-\d\d-\d\d$/.test(set.duedate)) return json({ errorMessages: [], errors: { duedate: 'Enter the date as yyyy-MM-dd.' } }, 400);
    if (set.description && set.description.type !== 'doc') return json({ errorMessages: [], errors: { description: 'Operation value must be an Atlassian Document.' } }, 400);
    // What's given by an id comes back whole, as Jira returns it.
    const everyone = [...Object.values(people), user('u-dee', 'Dee Okoro')];
    const who = (given) => given && everyone.find((u) => u.accountId === given.accountId);
    if ('reporter' in set) set.reporter = who(set.reporter);
    if (REVIEWERS in set) set[REVIEWERS] = set[REVIEWERS] && set[REVIEWERS].map(who);
    if (TEAM in set) set[TEAM] = set[TEAM] && teams.find((team) => team.id === set[TEAM].id);
    if ('issuetype' in set) set.issuetype = editable.issuetype.allowedValues.find((type) => type.id === set.issuetype.id);
    if (set.parent) set.parent = { key: set.parent.key, fields: { summary: issues.find((i) => i.key === set.parent.key)?.fields.summary } };
    Object.assign(f, set);
    // Lists change by operations: names are added and removed, and the rest stay.
    const named = (field) => (field === 'labels' ? (v) => v : (v) => v.name);
    for (const [field, ops] of Object.entries(body.update || {})) {
      for (const op of ops) {
        const name = named(field)(op.add ?? op.remove);
        f[field] = f[field].filter((has) => named(field)(has) !== name);
        if (op.add !== undefined) f[field].push(op.add);
      }
    }
    touch(); return json(undefined, 204);
  }
  if (m[2] === '/transitions' && req.method === 'GET') return json({ transitions: ways.map((name, k) => ({ id: String(11 + k * 10), name: 'Go to ' + name, to: status(name) })) });
  if (m[2] === '/transitions' && req.method === 'POST') { const k = (Number(body.transition.id) - 11) / 10; if (!ways[k]) return json({ errorMessages: ['Transition id is not valid for this issue.'] }, 400);
    f.status = status(ways[k]); touch(); return json(undefined, 204); }
  if (m[2] === '/assignee' && req.method === 'PUT') { f.assignee = body.accountId ? [...Object.values(people), user('u-dee', 'Dee Okoro')].find((u) => u.accountId === body.accountId) : null; touch(); return json(undefined, 204); }
  if (m[2] === '/editmeta' && req.method === 'GET') return json({ fields: editable });
  if (m[2] === '/comment' && !m[3] && req.method === 'POST') { const c = { id: String(20000 + (comments += 1)), author: people.me, created: ago(0), body: body.body }; f.comment.comments.push(c); touch(); return json(c, 201); }
  // A comment is changed or deleted by the one who wrote it.
  const said = m[2] === '/comment' && f.comment.comments.find((c) => c.id === m[3]);
  if (said && said.author !== people.me) return json({ errorMessages: ['You do not have permission to change this comment.'] }, 400);
  if (said && req.method === 'PUT') { said.body = body.body; touch(); return json(said); }
  if (said && req.method === 'DELETE') { f.comment.comments = f.comment.comments.filter((c) => c !== said); touch(); return json(undefined, 204); }
  return json({ errorMessages: ['Not found'] }, 404);
});
const seen = [];
server.listen(port, '127.0.0.1', () => console.log(`fake Jira on ${site}`));
