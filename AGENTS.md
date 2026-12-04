# Notes for agents

Read `README.md` first for what the apps are and how the repo is laid out.

## Checks

Run these from the repo root before calling a change done. Both must be clean.

```sh
nix develop --command sh -c 'cargo test -q; cargo clippy -q --target wasm32-unknown-unknown'
```

For anything a user sees, also check it in a browser with the smoke tests in `tests/browser` (its README says
how). Look at a screenshot yourself; passing tests don't show that a screen looks right.

## Safety

- **Never write to real GitHub or Jira while testing.** Test against the fakes in `tests/browser` only. Never
  confirm a `:w` plan against a real site.
- The Jira proxy holds a real API token when a person runs it. Don't send requests to a proxy you didn't start,
  and use the test ports in `tests/browser/README.md`, not the ones a person runs the apps on.
- Build test copies into their own cargo target dir (`tests/browser/build.sh` does). Two trunk builds into one
  target dir break each other.

## How the apps behave

- **Every action is a named command.** Variants are subcommands (`fold open`, `next file`), written with a
  hyphen in a key binding (`map zo fold-open`). Actions you'd only press a key for stay out of the `:` list and
  show under `:help`.
- **Changes to a remote are staged, never sent at once.** They show at once, can be undone, appear in the
  `:w` plan, and are sent only when the plan is confirmed.
- **Vim keys keep vim's meaning.** Use the key vim uses when one fits: `i` and `a` put the caret in the text
  under the cursor, `o` opens a new thing below, `dd` removes. Never give a key a job that clashes with what
  it means in vim. When nothing fits, put the new binding under `g`, like `gx`.
- **Key hints appear only in the `:help` list, right-click menus and hover tooltips**, never in always-visible text.
- **What acts on a single click gets a hover state and a pointer.** What a click only selects gets neither;
  those open on a double click or Enter.
- **Don't make the user wait on the network.** Fetch what they're likely to open ahead of time, and show a
  skeleton when something has to load.
- **Command descriptions are short**, about 36 characters at most, so they fit the list.
- **A key can mean different things on different screens**: a binding to a command that only one screen has
  applies on that screen alone.
- Settings live in the config file (`:config`), one command a line. A command typed after `:` that the config
  can hold is saved there.

## How the code is written

Optimise for the reader.

- Keep diffs small and the code simple. Simplicity comes before completeness.
- Prefer plain functions with explicit inputs over methods that read shared state: a pure core (`view.rs`,
  `model.rs`, `rc.rs`) with the browser at the edges (`main.rs`, `render.rs`). Pure logic gets a unit test.
- Code should read without comments. Comment interfaces and what isn't obvious, in plain words.
- Share between apps through `crates/modeline` when both need the same thing. Leave app-specific code in the app
  rather than forcing an abstraction.
- Write code that is easy to delete.

## Commits

Use Conventional Commits with an imperative subject in simple language, like
`fix(review): keep the cursor on its row after a refresh`.
