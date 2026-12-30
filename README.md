# rex-annotate

Annotate text you select in [Rex](https://www.superlogical.com/rex/) terminals, collect the notes per session, and paste them as one Markdown message into any block, such as a coding agent's prompt.

Select some output, press **⌘A**, type a comment, press **⌘S**. Repeat across windows and blocks. In the block you want to send them to, press **⌘S** to paste and send them all, or **⌘⇧S** to paste without pressing Enter. **⌘⇧A** opens a manager for everything you've saved.

## Requirements

- Rex with **Copy on Selection** turned on (Settings), so a mouse selection lands on the clipboard. rex-annotate also runs Rex's Copy action, which covers keyboard selections.
- Python 3.9 or later (standard library only).
- A clipboard tool: `pbpaste`/`pbcopy` on macOS; `wl-paste`/`wl-copy`, `xclip` or `xsel` on Linux.

## Install

```sh
git clone <this repo> rex-annotate
cd rex-annotate
./install.sh
```

`install.sh` links `lua/rex-annotate` into Rex's config directory (`~/.config/rex/`, or the directory of `$REX_CONFIG`), next to `init.lua`, where Rex's `require` finds it. Then add this line to `init.lua`:

```lua
require("rex-annotate").setup{}
```

and reload the config with `rex config reload`. Or run `./install.sh --enable`, which copies `init.lua` to `init.lua.bak-<timestamp>` first, appends the line if it isn't there, checks the config and reloads it.

## Keys

| Key | Where | What it does |
| --- | --- | --- |
| ⌘A | any block | Open the annotate window for the current selection. **This replaces Rex's Select All (`pane.select_all`).** |
| ⌘⇧A | any block | Open the manager. |
| ⌘S | any block | Paste this session's pending annotations into the block and press Enter. |
| ⌘S | annotate window | Save the annotation. |
| ⌘⇧S | any block | Paste this session's pending annotations without pressing Enter. |
| Esc | annotate window | Cancel. |

Terminals never receive ⌘ keys, so the Lua bindings decide what ⌘S means: in an annotate or manager window they pass it on as Ctrl+S, the windows' save key; anywhere else they paste. Ctrl+S works inside the windows too.

Change or turn off any key in `setup`:

```lua
require("rex-annotate").setup{
  keys = {
    annotate = "cmd+a",       -- set to false to leave Select All alone, then bind another key
    manager = "cmd+shift+a",
    send = "cmd+s",
    paste = "cmd+shift+s",
  },
}
```

The four actions are also in the command palette under **Annotate**: `rex_annotate`, `rex_annotate_manager`, `rex_annotate_send` and `rex_annotate_paste`.

## The annotate window

A floating window over the current window shows where the selection came from (session, window, block and working directory), the selection itself, and a comment box. Long selections show their first and last lines with a `+N lines` marker; the whole text is saved. If the clipboard is empty it says so, and you can still save a comment on its own, or copy something and press Ctrl+R to read the clipboard again.

The comment box takes Enter for new lines, arrow keys, Home/End (Ctrl+A/Ctrl+E), Ctrl+U to clear to the start of the line and Ctrl+W to delete a word.

## The manager

Pending annotations are shown as a tree: session → window → block → annotations, with counts. The session you opened it from is expanded and first; sessions that no longer exist are marked `(closed)`. Tab switches to the history, where annotations are grouped by paste: `Pasted <when> → <block> (pasted + Enter)`, or `(pasted only)` if Enter wasn't pressed.

| Key | Action |
| --- | --- |
| e, ⏎ | Edit the comment (⌘S or Ctrl+S saves, Esc cancels); ⏎ on a group opens or closes it |
| y | Copy the annotation, or everything under the group, as Markdown |
| c | Copy all pending annotations of this session |
| C | Copy all pending annotations of this session, then move them to history |
| d | Delete the annotation |
| D | Clear the pending annotations under the cursor's session, window or block, or the one under the cursor (asks first). With a filter, only the ones shown |
| space | Mark or unmark (on a group: everything under it) |
| p | Paste the marked annotations into the block the manager was opened from, without Enter |
| r | Restore an annotation, or a whole paste, from history to pending |
| / | Filter by text in selections, comments, names and directories; Esc clears it |
| Tab | Switch between pending and history |
| ↑↓ j k, ← → h l | Move, close and open groups |
| q, Esc | Quit |

## What gets pasted

⌘S and ⌘⇧S paste every pending annotation of the current session, from all its windows and blocks, grouped by block:

````markdown
## Annotations on terminal selections

### Annotation 1 (my-project / tab 1 / 190cc8, ~/src/api)
Comment on:
```
FAILED tests/test_api.py::test_login
```
> Why does this fail only on CI?

### Annotation 2 (my-project / review / claude, ~/src/api)
Comment on:
```
def login(user):
```
> Rename to sign_in
````

Names follow Rex's: a block shows its label if you renamed it, otherwise the terminal's title, otherwise its short ID (the last six hex digits); a window shows its label if you renamed it, otherwise `tab N`.

Pasting always moves the pasted annotations to history, recording when, into which block, and whether Enter was sent. Restore them from the manager if you need them again.

## Storage

One JSON file per Rex session in `$XDG_DATA_HOME/rex-annotate/` (default `~/.local/share/rex-annotate/`), or `$REX_ANNOTATE_DIR`, or the `data_dir` setup option:

```json
{
  "version": 1,
  "session": {"id": "session:…", "label": "my-project"},
  "blocks": {
    "block:…": {"id": "block:…", "label": "shell", "title": "", "cwd": "/work/src/api",
                "window": {"id": "window:…", "label": "Window 8082d101", "index": 1}}
  },
  "pending": [{"id": "a1", "block": "block:…", "captured_at": "…", "selection": "…", "comment": "…"}],
  "history": [{"id": "p3", "pasted_at": "…", "into": "block:…", "into_name": "…", "sent": true, "annotations": ["…"]}],
  "next_id": 4
}
```

Full session, window and block IDs are stored, along with the names, tab index, terminal title and working directory as they were when you annotated. Every change is made under a per-session lock and written to a temp file that replaces the old one, so the windows and the CLI can work on the same session at once.

Rex runs the Lua actions and the windows with its own environment, so an `XDG_DATA_HOME` set only in your shell's startup files may not reach them. Use `data_dir` to pin the location:

```lua
require("rex-annotate").setup{ data_dir = "~/notes/rex-annotate" }
```

## Command line

Everything goes through `bin/rex-annotate`, which the Lua module and the windows call too:

```
rex-annotate add --session S --block B [--comment C] [--selection TEXT]   # selection from stdin otherwise
rex-annotate list [--session S] [--history] [--json]
rex-annotate render --session S [--json]         # the pending Markdown; --json adds the annotation IDs
rex-annotate paste --session S --block B [--send]  # paste through the rex CLI and move to history
rex-annotate move-to-history --session S --block B --ids ID... [--sent] [--context JSON]
rex-annotate edit --session S ID --comment C
rex-annotate delete --session S ID...
rex-annotate clear --session S [--window W] [--block B]
rex-annotate restore-from-history --session S (--paste P | --ids ID...)
rex-annotate annotate|manager --session S --block B
rex-annotate path --session S                    # the session's store file
rex-annotate rex-path                            # the rex CLI it uses
```

The keys don't wait on the `rex` CLI: the Lua module makes the Rex calls itself. ⌘A asks the app to copy the selection and waits for it, looks up the names and directory, and passes them to the window with `--context`. ⌘S and ⇧⌘S get the Markdown from `render --json`, paste it, then record the paste with `move-to-history`.

The manager, and commands you run yourself, talk to Rex with the `rex` CLI, found from `$REX_ANNOTATE_REX`, then `$REX_BIN_DIR` and `PATH` (Rex sets both in its terminals), then on macOS the server the app runs (`~/Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/…/rex`) and the copy inside the app. The lookup only accepts a file named exactly `rex`, because the case-insensitive filesystem would otherwise match the app's own `Rex` binary.

## Other options

```lua
require("rex-annotate").setup{
  python = "/usr/bin/python3",   -- run bin/rex-annotate with this interpreter
  bin = "/path/to/rex-annotate", -- where bin/rex-annotate is, if not found next to the Lua module
  copy = true,                   -- also run Rex's Copy action before reading the clipboard
  bounds = {                     -- floating window positions, as fractions of the window
    annotate = { 0.15, 0.15, 0.7, 0.6 },
    manager = { 0.06, 0.06, 0.88, 0.88 },
  },
}
```

## Tests

```sh
python3 -m pytest
```

Or with [mise](https://mise.jdx.dev), which sets up Python and a `.venv` with pytest:

```sh
mise run setup   # once
mise run test
```

The tests use temporary store directories and a stand-in `rex` CLI. If `luac`, `luajit` or `lua` is installed they check the Lua module's syntax, and if the real `rex` CLI is found they load a config that requires the module with `rex config check`.

The plugin is being ported to Rust (`Cargo.toml`, `src/`). So far that's the store, which writes the same files as the Python one, the display names and pasted Markdown, the client that calls the `rex` CLI, clipboard access, both windows, and every CLI command. The plugin still opens the Python windows. Run the Rust commands with `cargo run -- <command>`. The Rust `paste --send` differs in one case: if the paste works but pressing Enter fails, it still moves the annotations to history, recorded as pasted without Enter, so pasting again doesn't repeat them. `tests/test_annotate_window.py` and `tests/test_manager_window.py` run the Rust windows in a pseudo-terminal with stand-in clipboard tools and a stand-in `rex`. `tests/test_cli.py` runs on both CLIs, and `tests/test_cli_parity.py` runs one sequence of commands on both and compares the output, the files and the calls to a stand-in `rex`, with timestamps replaced by `<TIME>`. `tests/fixtures/make_fixtures.py` has the Python code run fixed inputs (the store operations in `tests/fixtures/store/scenario.json`, the Markdown and names cases in the script) and writes what it produces; the Rust tests run the same inputs and must produce the same bytes.

The Rust annotate window (`rex-annotate annotate`) differs from the Python one in a few ways:

- Esc or Ctrl+C with a comment typed asks first; press it again to discard the comment. Any other key takes the question back.
- If saving fails, the window stays open with the comment and shows the error.
- Ctrl+Z undoes the last edit; a paste is one edit.
- Long comments wrap between words, and Tab inserts spaces up to the next multiple of four columns.
- Words also end at punctuation.

```sh
mise run test:rust   # cargo test
mise run lint:rust   # cargo fmt --check and clippy
```

`tests/e2e/run_e2e.py` tests the installed plugin in the running Rex app on macOS. It opens a session of its own, presses ⌘A, ⌘S, ⇧⌘S and ⇧⌘A as real key presses (posted with CoreGraphics), checks the windows, the store and what was pasted, then removes the session and its store file and puts your clipboard text back. The terminal app you run it from needs Accessibility access, to post the keys, and Automation (System Events) access, to check that Rex is in front. Rex comes to the front while it runs, so don't type until it switches back (`--back-to APP`, default Ghostty).

```sh
mise run e2e            # or: python3 tests/e2e/run_e2e.py
mise run e2e:measure    # then time 5 annotate → save → paste runs (--measure 5)
```

`--measure` prints how long each part takes, seen from outside (key press to window, to selection, to pasted text, to the store) and from inside the plugin's own processes (each `rex` call, the clipboard read, the wait for the copy, the store).

`tests/integration/headless.py` tests the plugin on Linux without the app. It starts its own X server (Xvfb, for the clipboard) and its own Rex server in a temporary folder, loads a config that requires the plugin, runs the actions with `rex do`, types into the windows with `rex send` and `rex send-key`, and checks the store and the pasted text. It needs `rex`, `Xvfb` and `xclip`, and refuses to run anywhere but Linux. On a Mac, run it in a throwaway Ubuntu container instead (`$CONTAINER_CLI`, default `docker`):

```sh
mise run integration             # on Linux
mise run integration:container   # anywhere with a container runtime
```

CI (`.github/workflows/ci.yml`) runs the unit tests on Linux and macOS, and on the oldest supported Python, then the headless integration test on Linux with the real `rex`. On macOS it installs the Rex app, so the tests also use the CLI inside it.

### Timing log

Set `REX_ANNOTATE_TRACE` to a file, or create `trace.jsonl` in the store folder, and every `rex-annotate` command appends one JSON line per step: how long each `rex` call, clipboard read and store write took, and when the window was drawn, the selection shown and the paste made. Each line has the command, its process ID and the wall-clock time. Delete the file to turn it off.

## Learnings

[LEARNINGS.md](docs/LEARNINGS.md) explains the surprises behind some of the design: why the clipboard tool's output goes to `/dev/null`, why Option keys wait 50 ms, why the Rex calls are made in Lua, and how the end-to-end test presses keys.

## License

MIT
