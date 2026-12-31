# rex-annotate

Annotate text you select in [Rex](https://www.superlogical.com/rex/) terminals, collect the notes per session, and paste them as one Markdown message into any block, such as a coding agent's prompt.

Select some output, press **⌘A**, type a comment, press **⌘S**. Repeat across windows and blocks. In the block you want to send them to, press **⌘S** to paste and send them all, or **⌘⇧S** to paste without pressing Enter. **⌘⇧A** opens a manager for everything you've saved.

## Requirements

- Rex with **Copy on Selection** turned on (Settings), so a mouse selection lands on the clipboard. rex-annotate also runs Rex's Copy action, which covers keyboard selections.
- Rust 1.89 or later, to build the program. Get it from [rustup.rs](https://rustup.rs).
- A clipboard tool: `pbpaste`/`pbcopy` on macOS; `wl-paste`/`wl-copy`, `xclip` or `xsel` on Linux.

## Install

```sh
git clone <this repo> rex-annotate
cd rex-annotate
./install.sh
```

`install.sh` builds the program, `bin/rex-annotate`, with `cargo`. The first build downloads its dependencies. It then links `lua/rex-annotate` into Rex's config directory (`~/.config/rex/`, or the directory of `$REX_CONFIG`), next to `init.lua`, where Rex's `require` finds it. Then add this line to `init.lua`:

```lua
require("rex-annotate").setup{}
```

and reload the config with `rex config reload`. Or run `./install.sh --enable`, which copies `init.lua` to `init.lua.bak-<timestamp>` first, appends the line if it isn't there, checks the config and reloads it.

Run `./install.sh` again after you update the repo, to rebuild the program.

## Keys

| Key | Where | What it does |
| --- | --- | --- |
| ⌘A | any block | Open the annotate window for the current selection. **This replaces Rex's Select All (`pane.select_all`).** |
| ⌘⇧A | any block | Open the manager. |
| ⌘S | any block | Paste this session's pending annotations into the block and press Enter. |
| ⌘S | annotate window | Save the annotation. |
| ⌘⇧S | any block | Paste this session's pending annotations without pressing Enter. |
| Esc | annotate window | Cancel. With a comment typed, press it twice. |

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

A floating window over the current window. It shows where the selection came from (session, window, block and working directory), the selection itself, and a comment box. A long selection shows its first and last lines with a `… +N lines …` marker between them; the whole text is saved.

If the clipboard is empty, the window says so. You can still save a comment on its own, or copy something and press Ctrl+R to read the clipboard again.

Esc or Ctrl+C closes the window. If you typed a comment, it asks first: press the key again to discard the comment, or any other key to go on. If saving fails, the window stays open with your comment and shows the error.

These keys work in the comment box, and when you edit a comment in the manager:

| Key | Action |
| --- | --- |
| ⏎ | New line |
| Arrow keys | Move the cursor |
| ⌥← ⌥→ | Move by a word |
| Home, End, Ctrl+A, Ctrl+E | Go to the start or end of the line |
| ⌥⌫, Ctrl+W | Delete the word before the cursor |
| ⌥⌦, ⌥D | Delete the word after the cursor |
| Ctrl+U | Delete to the start of the line |
| Ctrl+Z | Undo |
| Tab | Insert spaces up to the next multiple of four columns |

The ⌥ keys need a terminal that sends Option as Meta.

## The manager

The manager lists the annotations of every session. Pending ones are a tree: session → window → block → annotations, with counts. The session you opened the manager from comes first and is expanded. Sessions that no longer exist come last and are marked `(closed)`.

Tab switches to the history, which groups each session's annotations by paste: `Pasted <when> → <block> (pasted + Enter)`, or `(pasted only)` if Enter wasn't pressed.

A box below the list previews the annotation under the cursor. Comments are edited in the same box.

| Key | Action |
| --- | --- |
| e, ⏎ | On a pending annotation, edit the comment: ⌘S or Ctrl+S saves, Esc or Ctrl+C cancels without asking. On a group, open or close it |
| y | Copy the annotation, or everything under the group, as Markdown |
| c | Copy all pending annotations of the session you opened the manager from |
| C | The same, then move them to history |
| d | Delete the annotation, without asking. On a pending group, delete everything under it (asks first) |
| space | Mark or unmark a pending annotation, or everything under a group |
| x | Delete the marked annotations (asks first) |
| p | Paste the marked annotations into the block you opened the manager from, without Enter, and close the manager. With nothing marked, paste the pending annotation under the cursor. Annotations that were pasted or deleted elsewhere in the meantime are left out; if none are left, the manager stays open and says so |
| r | In the history, move an annotation or a whole paste back to pending |
| Tab | Switch between pending and history |
| ! | List the errors since the manager opened; Esc closes the list. The bottom of the window shows how many there are |
| ↑ ↓, j k | Move by a row |
| Page Up, Page Down | Move by ten rows |
| Home, End, g G | Go to the first or last row |
| → l | Open a group |
| ← h | Close a group; on a closed group or an annotation, go to the group it is in |
| q, Esc, Ctrl+C | Quit |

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

Pasting always moves the pasted annotations to history, recording when, into which block, and whether Enter was pressed. Restore them from the manager if you need them again.

## Storage

One JSON file per Rex session in `$XDG_DATA_HOME/rex-annotate/` (default `~/.local/share/rex-annotate/`), or `$REX_ANNOTATE_DIR`, or the `data_dir` setup option:

```json
{
  "version": 1,
  "session": {"id": "session:…", "label": "my-project"},
  "windows": {"window:…": {"label": "Window 8082d101", "index": 1}},
  "blocks": {"block:…": {"window": "window:…", "label": "shell", "title": "", "cwd": "/work/src/api"}},
  "pending": [{"id": "a1", "block": "block:…", "captured_at": "…", "selection": "…", "comment": "…"}],
  "history": [{"id": "p3", "pasted_at": "…", "pasted_into": "block:…", "pasted_into_name": "…", "pressed_enter": true,
               "annotations": ["…"]}],
  "next_id": 4
}
```

Full session, window and block IDs are stored, along with the names, tab index, terminal title and working directory each window and block had when you last annotated it or pasted into it. Every change is made under a per-session lock and written to a temp file that replaces the old one, so the windows and the CLI can work on the same session at once.

Rex runs the Lua actions and the windows with its own environment, so an `XDG_DATA_HOME` set only in your shell's startup files may not reach them. Use `data_dir` to pin the location:

```lua
require("rex-annotate").setup{ data_dir = "~/notes/rex-annotate" }
```

## Command line

Everything goes through `bin/rex-annotate`, which the Lua module and the windows call too:

```
rex-annotate add --session S --block B [--comment C] [--selection TEXT]   # selection from stdin otherwise
rex-annotate list [--session S] [--view pending|history] [--json]   # pending by default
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

Both windows run in a small `sh` script that asks Rex to close their block when the program is done. Rex then returns the focus to the pane you came from; when a program just exits, it focuses the last pane instead. After an error the window stays open, so you can read the message.

The manager, and commands you run yourself, talk to Rex with the `rex` CLI, found from `$REX_ANNOTATE_REX`, then `$REX_BIN_DIR` and `PATH` (Rex sets both in its terminals), then on macOS the server the app runs (`~/Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/…/rex`) and the copy inside the app. The lookup only accepts a file named exactly `rex`, because the case-insensitive filesystem would otherwise match the app's own `Rex` binary.

## Other options

```lua
require("rex-annotate").setup{
  bounds = {                     -- floating window positions, as fractions of the window
    annotate = { 0.15, 0.15, 0.7, 0.6 },
    manager = { 0.06, 0.06, 0.88, 0.88 },
  },
}
```

## Tests

```sh
cargo test
python3 -m pytest
```

Or with [mise](https://mise.jdx.dev), which sets up Rust, Python and a `.venv` with pytest:

```sh
mise run setup       # once
mise run test        # pytest
mise run test:rust   # cargo test
mise run lint:rust   # cargo fmt --check and clippy
```

The Rust tests are unit tests. The pytest tests run the program's commands, and its windows in a pseudo-terminal, with temporary store directories and stand-ins for `rex` and the clipboard tools. They build the program with `cargo build` first, or use the one `$REX_ANNOTATE_RUST_BIN` names. If `luajit` or `lua` is installed they also run the Lua module, and if the real `rex` CLI is found they load a config that requires the module with `rex config check`.

The two integration tests run the whole plugin with a real Rex. `tests/integration/app` tests the installed plugin in the running Rex app on macOS. It opens a session of its own, presses ⌘A, ⌘S, ⇧⌘S and ⇧⌘A as real key presses (posted with CoreGraphics), checks the windows, the store and what was pasted, then removes the session and its store file and puts your clipboard text back. The terminal app you run it from needs Accessibility access, to post the keys, and Automation (System Events) access, to check that Rex is in front. Rex comes to the front while it runs, so don't type until it switches back (`--back-to APP`, default Ghostty).

```sh
mise run integration:app
mise run integration:app:measure    # then time 5 annotate → save → paste runs
```

`--measure` prints how long each part takes, seen from outside (key press to window, to selection, to pasted text, to the store) and from inside the plugin's own processes (each `rex` call, the clipboard read, the wait for the copy, the store).

`tests/integration/headless` tests the plugin on Linux without the app. It starts its own X server (Xvfb, for the clipboard) and its own Rex server in a temporary folder, loads a config that requires the plugin, runs the actions with `rex do`, types into the windows with `rex send` and `rex send-key`, and checks the store and the pasted text. Run it in a throwaway Ubuntu container (`$CONTAINER_CLI`, default `docker`), which gets a copy of the repo and builds the plugin:

```sh
mise run integration:headless
```

CI (`.github/workflows/ci.yml`) runs the Rust and pytest tests on Linux and macOS, and the headless test on Linux with the real `rex`. On macOS it installs the Rex app, so the tests also use the CLI inside it.

### Timing log

Set `REX_ANNOTATE_TRACE` to a file, or create `trace.jsonl` in the store folder, and every `rex-annotate` command appends one JSON line per step: how long each `rex` call, clipboard read and store write took, and when the window was drawn, the selection shown and the paste made. Each line has the command, its process ID and the wall-clock time. Delete the file to turn it off.

## Learnings

[LEARNINGS.md](docs/LEARNINGS.md) explains the surprises behind some of the design: why the clipboard tool's output goes to `/dev/null`, why Option keys wait 50 ms, why the Rex calls are made in Lua, and how the end-to-end test presses keys.

## License

MIT
