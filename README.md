# Vim-style work apps

Three small web apps you drive from the keyboard, the way you drive vim. Each is Rust compiled to WebAssembly and
draws itself on a canvas. They run in your browser, from a local dev server or from the demo below.

- **Review** (`apps/review`): review GitHub pull requests. An inbox of your notifications and saved searches,
  then a PR's conversation and diff with comments, approvals and merges.
- **Jira** (`apps/jira`): Jira boards. Your own views as tabs, each a list or a board, with issues you can move,
  assign, edit and create. See `apps/jira/README.md` for the local proxy it needs.
- **Kanban** (`apps/kanban`): a kanban board kept in your browser.

What they share:

- **Vim keys, or standard ones.** `:` lists and runs commands, `:help` lists keys, and `:config` edits a config file
  of views, key bindings, fonts and theme. The mouse works everywhere too.
- **Nothing is written until you say so.** Changes to GitHub or Jira are staged, can be undone, and are sent
  with `:w` only after a plan of the calls is shown and confirmed.

## Demo

- https://fjij.github.io/vimui/review/?demo is the review app with made-up pull requests. It answers from sample
  data in the page, so it needs no token and nothing you write is sent anywhere. Without `?demo` it's the real app.
- https://fjij.github.io/vimui/kanban/ is the kanban app.

Each installs as an app of its own from there, and then opens without a network: use the browser's install
button, `:install` in the review app or `gA` in the kanban app. `pages/icons.py` draws their icons.

`.github/workflows/pages.yml` publishes both from `main`, with `pages/build.sh`.

## Run one

You need [Nix](https://nixos.org) with flakes, which provides Rust and [trunk](https://github.com/trunk-rs/trunk).

```sh
cd apps/review
nix develop ../.. --command trunk serve --release --address 127.0.0.1 --port 8081
```

Then open http://127.0.0.1:8081/. The review app asks for a GitHub token the first time: `:token <token>`. The
Jira app needs its proxy running first; its README says how.

## Layout

- `apps/` holds the three apps.
- `crates/vimkeys` parses key bindings and tracks key sequences and undo history.
- `crates/vimui` holds what the apps share: canvas drawing, themes, rows and animation, markdown, the command
  line, menus, the tab strip and the write plan.
- `tests/browser` holds browser smoke tests that run the apps against fakes of GitHub and Jira.

## Check a change

```sh
nix develop --command sh -c 'cargo test -q; cargo clippy -q --target wasm32-unknown-unknown'
```

`tests/browser/README.md` says how to run the browser tests.

## License

MIT. See `LICENSE`.
