# Jira

Jira boards with vim keys: your own views as tabs, each a list or a board's columns, issues with their
description, comments and details, and edits that are staged and only written with `:w`, after showing the plan.

## Run it

The app talks to Jira through a small local proxy, because Jira Cloud's REST API doesn't allow calls from a page
on localhost. The proxy forwards the app's calls to your site and adds your API token: `/rest/api/3/`, and from
Jira Software's API, a board's sprints and moving issues between sprints.

1. Start the proxy (Node 18 or later, no packages). Make an API token at
   https://id.atlassian.com/manage-profile/security/api-tokens.

   ```sh
   JIRA_SITE=https://your-site.atlassian.net \
   JIRA_EMAIL=you@example.com \
   JIRA_API_TOKEN=... \
   node apps/jira/proxy.mjs
   ```

2. Serve the app, from `apps/jira`:

   ```sh
   nix develop ../.. --command trunk serve --release --address 127.0.0.1 --port 8083
   ```

3. Open http://127.0.0.1:8083/.

The proxy listens on `127.0.0.1:8084` and only answers a page served from port 8083. To change either, set
`JIRA_PROXY_PORT` and `JIRA_PROXY_ORIGINS` (a comma-separated list like `http://127.0.0.1:9000`), and tell the app
with `:proxy http://127.0.0.1:<port>`.

What the proxy does and doesn't protect against:

- It listens only on `127.0.0.1`, forwards only the paths the app calls, and answers only requests whose
  `Origin` is the app's page. That stops other web pages in your browser from using your token.
- It does not stop other programs on your machine. Anything running as you can set the `Origin` header itself,
  and could read the token from the proxy's environment anyway. A shared secret would add nothing against that.

Known limit: edits are kept per browser tab. Two tabs of the app each hold their own copy of your staged
edits, and the last one to save wins. Use one tab.

## Use it

- `:` lists commands and `:help` lists keys. `:config` edits the config: views, keys, fonts.
- A view is a tab. Click a tab, or `gt` / `gT`, or `:tab <name>`. Each tab remembers where you were.
- `k` from the top of a view puts the cursor on the strip of tabs. There `h` / `l` walk the tabs, `g<` / `g>` move
  the tab, Enter or `i` edits its filter, `dd` removes it (`u` puts it back) and `j` goes back down. The mouse
  does the same: drag a tab to move it, double-click the filter to edit it, and `+` adds a view. `:rename`
  renames the showing view. Right-click a tab for all of these, and to show it as a list or a board and pick
  its grouping. When the tabs don't fit, the wheel or the arrows at their ends scroll them.
- `v` / `V`, Shift+arrows with standard keys, or a shift-click select several issues, in a list or down a
  board's column. What you do next is done to all of them. Esc clears the selection.
- A view is a config line, with more lines for how it shows. It is a list grouped by status unless they say otherwise:

  ```
  view "My sprint" sprint in openSprints() AND assignee = currentUser() ORDER BY rank
  layout "My sprint" board
  view Backlog statusCategory != Done ORDER BY rank
  group Backlog sprint
  ```

  `layout` is `list` or `board`; `group` is `status`, `sprint`, `assignee` or `none`. Groups are a list's folds and a
  board's columns. Within a group, issues stay in the order the JQL's `ORDER BY` gives. `:layout` (or `gb`) and
  `:group` change the showing tab and keep it in the config.
- The views it starts with search every project you can see. Add `project = KEY AND` to a view's JQL to keep it
  to one.
- `:filter assignee:me label:infra words` (or `g/`) narrows what shows for now; an empty filter shows everything
  again. `/` searches.
- Enter opens an issue. `>` and `<` move it to the next and previous status, `:status` to any, `ga` assigns, `gs`
  moves it to a sprint, `i` or `o` comments, and `:priority`, `:labels`, `:components` and `:versions` set the rest.
  `u` undoes.
- In an open issue, `i` (or Enter) edits what the cursor's row holds: the summary on the title, a detail on
  its row, the description, or a comment of yours, which `dd` deletes. Anywhere else `i` writes a comment.
  The details are the fields Jira says can be set on the issue, its own custom fields too, each under its
  name. `:set <field> <value>` sets any of them by name, like `:set due-date 2026-12-01` or
  `:set story-point-estimate 5`; `none` clears one. It takes text, numbers, days (`2026-12-01`), times
  (`2026-12-01 09:30`, in your time zone), one or several of the values Jira allows, people, words, and a
  parent's key. Cascading selects, teams, links between issues, attachments and time tracking can't be set.
- Text is written as markdown and goes to Jira in its own format: bold, italic, strikethrough, code, links,
  headings, lists, tasks, code blocks, quotes, lines across and tables. What markdown can't say, like a
  mention, a status, a panel or an attachment, shows in text you edit as a link like `[@Ana](adf:0)`: leave
  the link in and the thing stays as it was, wherever you move it. Text that drops one isn't kept.
- Drag a card to another column, or a row onto another group, to move it there: to that status, sprint or
  assignee. A selection of rows drags together.
- `o`, `:new <summary>`, the `+` in a board column's heading, or "New issue…" on a right-click makes an issue
  in the cursor's group: in that status, sprint, or for that person. It is an edit like the others: it shows
  marked `new`, opens, takes the same changes and drags, and `dd` removes it.   `:type` change what only a new issue can still change.
  - Its project is that of the issue under the cursor, or of the view's other issues, or `project = KEY` in
    the view's JQL, or the config's `project KEY`. Its type is the config's `issue-type` (Task to start with).
  - It also gets what the view's JQL plainly asks for, so that it shows in its tab once written:
    `labels = x` (or the first of `labels in (x, y)`), `assignee = currentUser()`, and `sprint in openSprints()`
    when just one sprint is running. A JQL with `OR` or `NOT` gives nothing. The plan shows all that is set.
  - `:w` makes the issue first, then moves it to its sprint and status and adds its comments. If Jira won't
    make it, it says why, and the issue stays in your edits.
- Nothing reaches Jira until `:w`, which shows what it would write and asks first.
