# Browser tests

A smoke test for each app, driving it in a browser against fakes. Nothing here reaches GitHub or Jira.

```sh
tests/browser/build.sh                 # the apps, into target/test
NODE_PATH=<where playwright-core is> node tests/browser/smoke-jira.js
NODE_PATH=<where playwright-core is> node tests/browser/smoke-review.js
NODE_PATH=<where playwright-core is> node tests/browser/smoke-kanban.js
NODE_PATH=<where playwright-core is> node tests/browser/smoke-demo.js     # the review app's ?demo
pages/build.sh                         # the site GitHub Pages serves, into target/pages
NODE_PATH=<where playwright-core is> node tests/browser/smoke-pages.js
```

Each script starts what it needs, prints a line per check, and exits non-zero if one failed.

- **The build** goes to `target/test`, a cargo target dir of its own. A `trunk serve` building into the usual
  `target` is left alone; two trunks building into one dir leave each other with a broken build.
- **Ports:** the Jira app on 8093, its test proxy on 8094 and the fake Jira on 8089; the review app on 8095; the Pages site on 8096; the kanban app on 8098.
  The page can reach only these. 8083 and 8084 are where the Jira app and its proxy run for real, with real
  credentials, so the tests never use them.
- **Playwright** isn't a dependency of the repo. Install `playwright-core` anywhere (`npm install playwright-core`
  in a scratch folder) and point `NODE_PATH` at its `node_modules`. The tests use the Chromium at
  `~/.cache/ms-playwright/chromium-1076`, or the one `CHROMIUM` names.
- `fake-jira.js` is an in-memory Jira that answers the REST calls the app makes, checks the proxy's
  Authorization header and records writes. `github-mock.js` answers GitHub's API inside the page.
  `static.js` serves a built app.
