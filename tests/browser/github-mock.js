// A mock of api.github.com for the review app's browser test: every call the app makes is answered here,
// in the page, so nothing reaches GitHub. `calls` collects the writes.
const now = new Date().toISOString();
const ago = (m) => new Date(Date.now() - m * 60000).toISOString();
const note = (id, n, reason, title, unread, at) => ({ id, reason, unread, updated_at: at,
  subject: { title, url: n ? `https://api.github.com/repos/o/r/pulls/${n}` : null, type: n ? 'PullRequest' : 'Issue' },
  repository: { full_name: 'o/r', html_url: 'https://github.com/o/r' } });
const ext = {
  1: { reviewRequests: { nodes: [{ asCodeOwner: true, requestedReviewer: { combinedSlug: 'o/infra', avatarUrl: 'https://avatars.githubusercontent.com/t/infra' } }, { asCodeOwner: false, requestedReviewer: { login: 'dave', avatarUrl: 'https://avatars.githubusercontent.com/u/dave' } }] },
       latestOpinionatedReviews: { nodes: [{ state: 'APPROVED', author: { login: 'carol', avatarUrl: 'https://avatars.githubusercontent.com/u/carol' }, onBehalfOf: { nodes: [{ combinedSlug: 'o/data' }] } }, { state: 'CHANGES_REQUESTED', author: { login: 'bob', avatarUrl: 'https://avatars.githubusercontent.com/u/bob' }, onBehalfOf: { nodes: [] } }] } },
  2: { reviewRequests: { nodes: [{ asCodeOwner: true, requestedReviewer: { combinedSlug: 'o/data' } }] }, latestOpinionatedReviews: { nodes: [] } },
};
const pr = (n, a, d, ci, files) => ({ pullRequest: { ...(ext[n] || {}), additions: a, deletions: d, changedFiles: n === 2 ? 150 : files.length, state: 'OPEN', isDraft: false,
  reviewDecision: n < 3 ? 'APPROVED' : 'REVIEW_REQUIRED', headRefOid: 'sha' + n, author: { login: 'alice' }, files: { nodes: files.map(path => ({ path, additions: path.length, deletions: 1 })) },
  commits: { nodes: [{ commit: { statusCheckRollup: { state: ci } } }] } } });
const patch = '@@ -30,4 +30,5 @@ fn main() {\n fn main() {\n-    println!("hi");\n+    println!("hello");\n+    let x = 1;\n }\n';
const body = [...Array(29).keys()].map(i => `// line ${i + 1}`).concat(['fn main() {', '    println!("hello");', '    let x = 1;', '}'], [...Array(10).keys()].map(i => `// tail ${i + 35}`)).join('\n');
// A title too long for any row, in a repo whose name is too long for its column.
const long = 'Teach the uploader to retry with backoff, ' + 'and to say why it gave up, '.repeat(8) + 'at last';
const calls = [];
const svg = c => `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="${c}"/><circle cx="32" cy="26" r="12" fill="#fff"/></svg>`;
const colors = { alice: '#e67e22', bob: '#2980b9', carol: '#27ae60', dave: '#8e44ad' };

// Answers GitHub's API, pictures and pages for `page`.
async function routes(page) {
  await page.route('https://avatars.githubusercontent.com/**', r => r.fulfill({ contentType: 'image/svg+xml', body: svg(colors[r.request().url().split('/').pop()] || '#999') }));
  await page.route('https://github.com/**', r => r.fulfill({ contentType: 'image/svg+xml', body: svg('#16a085') }));
  await page.route('https://api.github.com/**', async route => {
    const r = route.request(); const url = new URL(r.url()); const p = url.pathname;
    if (r.method() !== 'GET') calls.push(r.method() + ' ' + p + (r.postData() ? ' ' + r.postData() : ''));
    const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', headers: { 'access-control-allow-origin': '*' }, body: JSON.stringify(body) });
    if (r.method() === 'OPTIONS') return route.fulfill({ status: 204, headers: { 'access-control-allow-origin': '*', 'access-control-allow-headers': '*', 'access-control-allow-methods': '*' } });
    if (p === '/user') return json({ login: 'me' });
    if (p === '/user/teams') return json([{ slug: 'data', organization: { login: 'o' } }]);
    if (p === '/notifications') return json(url.searchParams.get('page') === '1' ? [
      note('n1', 1, 'review_requested', 'Add a hello', true, ago(5)),
      note('n2', 2, 'review_requested', 'Refactor the ingestion pipeline to use the new scheduler', false, ago(300)),
      note('n3', 3, 'author', 'My own PR', false, ago(60 * 30)),
      note('n4', null, 'mention', 'An issue that mentions you', true, ago(90)),
    ] : []);
    if (p === '/graphql' && r.postData().includes('search(type: ISSUE')) {
      const q = r.postData();
      const node = (n, title, sub) => ({ number: n, title, url: 'https://github.com/o/r/pull/' + n, updatedAt: ago(n * 10), viewerSubscription: sub, repository: { nameWithOwner: 'o/r' } });
      return json({ data: {
        s0: { nodes: [node(1, 'Add a hello', 'SUBSCRIBED'), node(5, 'Speed up the uploader', 'UNSUBSCRIBED')] },
        s1: { nodes: [node(6, 'Partition the events table', 'UNSUBSCRIBED')] },
        s2: { nodes: [node(7, 'Muted tooling change', 'IGNORED'), node(8, 'Add a lint for prompts', 'SUBSCRIBED')] },
        s3: { nodes: [node(3, 'My own PR', 'SUBSCRIBED'), { ...node(9, long, 'SUBSCRIBED'), repository: { nameWithOwner: 'o/a-repository-with-a-name-too-long-for-its-column' } }] } } });
    }
    if (p === '/graphql' && r.postData().includes('timelineItems') && /assignee \{[^}]*Team/.test(r.postData())) return json({ errors: [{ message: "Fragment on Team can't be spread inside Assignee" }] });
    if (p === '/graphql' && r.postData().includes('timelineItems')) {
      const actor = (login) => ({ login, avatarUrl: 'https://avatars.githubusercontent.com/u/' + login });
      return json({ data: { repository: { pullRequest: { viewerSubscription: 'SUBSCRIBED', reviewThreads: { nodes: [{ id: 'T9', isResolved: false, comments: { nodes: [{ databaseId: 9 }] } }] }, timelineItems: { nodes: [
        { __typename: 'PullRequestCommit', commit: { oid: 'a1b2c3d4e5', url: 'https://github.com/o/r/commit/a1b2c3d4e5', messageHeadline: 'Print hello instead of hi', committedDate: ago(60 * 24 * 4), author: { name: 'Alice', user: actor('alice') } } },
        { __typename: 'ReviewRequestedEvent', createdAt: ago(60 * 24 * 3 - 1), actor: actor('alice'), requestedReviewer: { combinedSlug: 'o/data', avatarUrl: 'https://avatars.githubusercontent.com/t/data' } },
        { __typename: 'LabeledEvent', createdAt: ago(60 * 24 * 2), actor: actor('bob'), label: { name: 'needs-tests' } },
        { __typename: 'HeadRefForcePushedEvent', createdAt: ago(60 * 20), actor: actor('alice'), beforeCommit: { abbreviatedOid: 'a1b2c3d' }, afterCommit: { abbreviatedOid: 'f00ba12' } },
        { __typename: 'CrossReferencedEvent', createdAt: ago(30), actor: actor('dave'), source: { number: 42, url: 'https://github.com/o/other/pull/42', title: 'Track greeting changes', repository: { nameWithOwner: 'o/other' } } },
      ] } } } } });
    }
    if (p === '/graphql' && r.postData().includes('assignableUsers')) {
      const word = JSON.parse(r.postData()).query.match(/query: \\?"([^"\\]*)/)[1].toLowerCase();
      const users = [['anna-k', 'Anna Kowalski'], ['dan', 'Daniel Anand'], ['erin', 'Erin Wu'], ['zed', 'Zed']].filter(([l, n]) => (l + n).toLowerCase().includes(word));
      const teams = [['o/analytics', 'Analytics'], ['o/web', 'Web']].filter(([l, n]) => (l + n).toLowerCase().includes(word));
      return json({ data: { repository: { assignableUsers: { nodes: users.map(([login, name]) => ({ login, name })) } }, organization: { teams: { nodes: teams.map(([combinedSlug, name]) => ({ combinedSlug, name })) } } } });
    }
    if (p === '/graphql') return json({ data: { p0: pr(1, 3, 1, 'SUCCESS', ['src/main.rs', 'README.md']), p1: pr(2, 1200, 340, 'FAILURE', ['src/a.rs']), p2: pr(3, 10, 0, 'PENDING', ['x']),
      r0: { c0: { text: '* @someone\n/src/ @o/data\n' }, c1: null, c2: null } } });
    if (p.endsWith('/contents/.gitattributes')) return route.fulfill({ status: 200, headers: { 'access-control-allow-origin': '*' }, body: '*.png linguist-generated=true\n' });
    if (p.includes('/contents/')) return route.fulfill({ status: 200, headers: { 'access-control-allow-origin': '*' }, body });
    if (p.startsWith('/notifications/threads/')) return route.fulfill({ status: 205, headers: { 'access-control-allow-origin': '*' }, body: '' });
    if (/\/pulls\/\d+$/.test(p)) return json({ title: p.endsWith('/9') ? long : 'Add a hello', user: { login: 'alice', avatar_url: 'https://avatars.githubusercontent.com/u/alice' }, body: '# Add a friendlier greeting\n\n## Summary\nPrints **hello** instead of `hi`, see [the issue](https://x).\n\n<!-- template comment -->\n- [x] tests\n- [ ] docs, *later*\n  1. nested step\n\n```rust\nlet x = 1;\n```\n> a quoted line\n\n### Testing\n\nRan the unit tests and a long paragraph of prose that should wrap nicely in a proportional font rather than a monospace one, so it reads like GitHub does.\n\n| File | Cover |\n|---|---:|\n| `a.py` | 90% |\n| long_name.py | 5% |', created_at: ago(60 * 24 * 3), head: { sha: 'sha1', ref: p.endsWith('/9') ? 'wh/' + 'a-branch-name-that-goes-on-'.repeat(8) + 'and-on' : 'wh/friendlier-greeting' }, base: { ref: 'main' }, html_url: 'https://github.com/o/r/pull/1' });
    if (p.endsWith('/files')) return json(url.searchParams.get('page') === '1' ? [
      { filename: p.includes('/pulls/9/') ? 'src/' + 'deeply/nested/'.repeat(12) + 'a_file_with_quite_a_long_name_too.rs' : 'src/main.rs', sha: 'm1', status: 'modified', additions: 2, deletions: 1, patch },
      { filename: 'README.md', sha: 'r1', status: 'added', additions: 1, deletions: 0, patch: '@@ -0,0 +1 @@\n+# Hello' },
      { filename: 'logo.png', status: 'added', additions: 0, deletions: 0 },
      { filename: 'src/app/config/settings.rs', previous_filename: 'src/core/config/settings.rs', status: 'renamed', additions: 0, deletions: 0 },
      { filename: 'docs/guide.md', previous_filename: 'docs/howto.md', status: 'renamed', additions: 1, deletions: 1, patch: '@@ -1,2 +1,2 @@\n # Guide\n-old line\n+new line' }] : []);
    if (p.endsWith('/comments') && !p.includes('/issues/')) return json(url.searchParams.get('page') === '1' ? [
      { id: 9, html_url: 'https://github.com/o/r/pull/1#discussion_r9', path: 'src/main.rs', line: 2, side: 'RIGHT', in_reply_to_id: null, created_at: ago(42), user: { login: 'bob', avatar_url: 'https://avatars.githubusercontent.com/u/bob' }, body: 'Related: [DEMO-1](u) and [PR](v)\n\nsome **bold** [l](u) and `code` [l2](u) and _it_ [l3](u)\n\nsee <https://x.y> ok, fixes https://github.com/o/r/pull/1 now' }] : []);
    if (p.endsWith('/replies') && r.method() === 'POST') return json({ id: 99 }, 201);
    if (p.endsWith('/reviews') && r.method() === 'GET') return json(url.searchParams.get('page') === '1' ? [
      { user: { login: 'carol', avatar_url: 'https://avatars.githubusercontent.com/u/carol' }, body: 'Looks good, one nit.', state: 'APPROVED', submitted_at: '2026-11-18T10:00:00Z' },
      { user: { login: 'bob', avatar_url: 'https://avatars.githubusercontent.com/u/bob' }, body: 'Please rename the variable first. See https://example.com/x, or https://github.com/o/r/pull/7.', state: 'CHANGES_REQUESTED', submitted_at: '2026-11-18T10:30:00Z' },
      { user: { login: 'dave', avatar_url: 'https://avatars.githubusercontent.com/u/dave' }, body: '', state: 'DISMISSED', submitted_at: '2026-11-18T10:40:00Z' },
      { user: { login: 'bob', avatar_url: 'https://avatars.githubusercontent.com/u/bob' }, body: '', state: 'COMMENTED', submitted_at: '2026-11-18T09:00:00Z' }] : []);
    if (/\/issues\/\d+\/comments$/.test(p)) return json(url.searchParams.get('page') === '1' ? [
      { id: 77, user: { login: 'me', avatar_url: 'https://avatars.githubusercontent.com/u/me' }, body: 'my first note', created_at: '2026-11-18T12:00:00Z' },
      { user: { login: 'dave', avatar_url: 'https://avatars.githubusercontent.com/u/dave' }, body: 'Coverage report passed\n<details>\n  <summary>Files missing coverage</summary>\n\n- src/main.rs (94%): missing lines 3-4\n\n</details>\n', created_at: '2026-11-18T11:00:00Z' }] : []);
    if (p.endsWith('/reviews')) return json({ id: 1 });
    return json({ message: 'Not Found' }, 404);
  });
}

module.exports = { routes, calls };
