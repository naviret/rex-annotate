# Development

How to build rex-annotate, test it, and find your way in the code. [LEARNINGS.md](LEARNINGS.md) explains why some parts look the way they do.

## Set up

With [mise](https://mise.jdx.dev), which installs Rust, Python and the test tools:

```sh
mise run setup
mise run test:rust
mise run test
mise run lint:rust
```

Without mise you need Rust 1.89 or later, and Python 3 with pytest for the tests that run the program from outside:

```sh
cargo test
python3 -m pytest
```

To use your build in Rex, run `./install.sh`. It builds `bin/rex-annotate` and links `lua/rex-annotate` into Rex's config folder, or into the folder of `$REX_CONFIG`. Run it again after you change Rust code. After you change `init.lua`, run `rex config reload`.

## How it works

Rex loads `lua/rex-annotate/init.lua`, which binds the keys. The Lua module makes the calls to Rex. The Rust program does the rest: it keeps the annotations, writes the Markdown and draws the windows.

- **⌘A** asks the app to copy the selection and waits for it. It looks up the names and the folder of the pane, and opens a floating window that runs `rex-annotate annotate --context JSON`.
- **⌘S and ⇧⌘S** get the text from `rex-annotate render --json`, paste it, and record the paste with `rex-annotate move-to-history`. ⌘S also presses Enter, which sends the message. In the plugin's own windows, ⌘S arrives as Ctrl+S, because a terminal program never receives ⌘ keys.
- **⇧⌘A** opens a floating window that runs `rex-annotate manager`. The manager calls Rex through the `rex` command.
- **When a window closes**, the focus goes back to the pane you came from. If a program just exits, Rex focuses the last pane instead. So the Lua module runs each window's program in a small `sh` script, `RUN_THEN_CLOSE` in `init.lua`, that asks Rex to close the block once the program is done. After an error the window stays open, so you can read the message.

## The code

| Path | What is in it |
| --- | --- |
| `lua/rex-annotate/init.lua` | The Rex plugin: settings, keys, and the calls to Rex |
| `src/main.rs`, `src/lib.rs` | The program's entry point and its modules |
| `src/cli.rs` | The commands and their options |
| `src/store.rs` | The session files: reading, locking, writing, and every change to them |
| `src/paste.rs` | Pasting annotations and moving them to history |
| `src/trace.rs` | The timing log |
| `src/system/clipboard.rs` | The clipboard tools |
| `src/system/process.rs` | Running a program with a time limit |
| `src/system/rex.rs` | Finding the `rex` command and calling it |
| `src/text/markdown.rs` | The Markdown that is pasted |
| `src/text/names.rs` | Names for sessions, windows and panes |
| `src/text/collapse.rs`, `src/text/time.rs` | Short forms of long texts and of times |
| `src/windows/annotate.rs` | The annotate window |
| `src/windows/manager.rs`, `src/windows/manager/tree.rs` | The manager and its list |
| `src/windows/comment_box.rs` | The box a comment is typed in |
| `src/windows/draw.rs`, `src/windows/terminal.rs` | Drawing helpers, the terminal's state, and key presses |

The Rust unit tests of a file are in a `tests.rs` in the folder of the same name, for example `src/store/tests.rs`. The tests of `src/trace.rs` and `src/text/time.rs` are in the files themselves.

## Tests

| Command | What it tests | Needs |
| --- | --- | --- |
| `mise run test:rust` | The Rust unit tests | |
| `mise run test` | The commands, the windows, `install.sh` and the Lua module, from outside | |
| `mise run integration:headless` | The whole plugin with a Rex server on Linux, without the app | Docker |
| `mise run integration:app` | The whole plugin in the Rex app, with real key presses | macOS, Rex with the plugin installed |

**pytest** builds the program with `cargo build`, or uses the one in `$REX_ANNOTATE_RUST_BIN`. The tests that run its commands and windows use temporary folders and stand-ins for `rex` and the clipboard tools. If `luajit` or `lua` is installed, pytest also runs the Lua module. If it finds the real `rex`, it loads the module with `rex config check`.

**The headless test** runs in an Ubuntu container that gets a copy of the repo. It runs pytest there too. Set `CONTAINER_CLI` to use another tool, such as `podman`.

**The app test** works in a Rex session of its own and removes it at the end. It presses real keys, so Rex comes to the front, and you must not type until it is done. The terminal you start it from needs two permissions in System Settings, under Privacy & Security: Accessibility, and Automation for System Events. It tests the plugin that Rex has loaded, so run `./install.sh` first. When it is done, it brings Ghostty to the front. For another app, start it with:

```sh
python3 tests/integration/app/run.py --back-to Terminal
```

`mise run integration:app:measure` also repeats annotate, save and paste five times and prints how long each part takes.

### CI

`.github/workflows/ci.yml` runs for pull requests and for pushes to `main`:

| Job | Where | What it runs |
| --- | --- | --- |
| pytest | Linux and macOS | `mise run test`. On macOS with the Rex app and LuaJIT installed |
| rust | Linux and macOS | `mise run lint:rust` and `mise run test:rust` |
| integration | Linux | `install.sh`, pytest with the real `rex`, and the headless test |

## Releases

`mise run package TARGET` builds the archive for one platform into `dist/`, for example with the target `aarch64-apple-darwin`. `scripts/package-release.sh` lists the four targets. The archive has the program, the Lua module, the README and the licenses, which [cargo-about](https://github.com/EmbarkStudios/cargo-about) collects.

`.github/workflows/release.yml` builds and tests all four on GitHub. Start it by hand to try them; the archives stay with the run. To release a version:

1. Set the version in `Cargo.toml` and add a section for it to `CHANGELOG.md`.
2. Push a tag with that version, such as `v0.1.0`. The workflow writes a draft release.
3. Try the files of the draft, then publish it.

## The session file

Each Rex session has one JSON file in the store folder, `~/.local/share/rex-annotate` by default. Its name is the session ID with `_` for the colon.

```json
{
  "version": 1,
  "session": {
    "id": "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e",
    "label": "my-project"
  },
  "windows": {
    "window:01a25b89-ba8e-791c-86e2-7aa6e8b49aa3": {
      "label": "Window e8b49aa3",
      "index": 1
    }
  },
  "blocks": {
    "block:01a25b89-ba6c-7789-a541-dce7b2190cc8": {
      "window": "window:01a25b89-ba8e-791c-86e2-7aa6e8b49aa3",
      "label": "tests",
      "title": "zsh",
      "cwd": "/work/src/api"
    }
  },
  "pending": [
    {
      "id": "a4",
      "block": "block:01a25b89-ba6c-7789-a541-dce7b2190cc8",
      "captured_at": "2026-12-30T19:52:10Z",
      "selection": "def login(user):",
      "comment": "Rename this to log_in.",
      "edited_at": "2026-12-30T19:53:02Z"
    }
  ],
  "history": [
    {
      "id": "p3",
      "pasted_at": "2026-12-30T19:47:06Z",
      "pasted_into": "block:01a25b89-ba6c-7789-a541-dce7b258f87c",
      "pasted_into_name": "my-project / tab 1 / claude",
      "pressed_enter": false,
      "annotations": [
        {
          "id": "a1",
          "block": "block:01a25b89-ba6c-7789-a541-dce7b2190cc8",
          "captured_at": "2026-12-30T19:45:18Z",
          "selection": "FAILED tests/test_api.py::test_login",
          "comment": "Why does this fail only on CI?"
        }
      ]
    }
  ],
  "next_id": 5
}
```

| Field | What it holds |
| --- | --- |
| `version` | The version of the format. The program refuses a file with another version |
| `windows`, `blocks` | What was last seen of each window and pane: names, tab number, title and folder. Empty text means that it isn't known |
| `pending` | The annotations that aren't pasted yet. `edited_at` is there only if the comment was edited |
| `history` | One entry per paste. If the text was copied with `C` in the manager, `pasted_into` and `pasted_into_name` are `clipboard` |
| `next_id` | The number for the next ID. Annotations (`a4`) and pastes (`p3`) share it |

Times are in UTC. Some names in the file are not shown as they are: a pane with Rex's default label, `shell`, shows its title, and a window with a default label, such as `Window e8b49aa3`, shows as `tab 1`.

A program that writes these files must hold an exclusive `flock` on the `.lock` file next to the session file. rex-annotate writes a temporary file and renames it over the old one, so a reader never sees half a file.

## The timing log

The program can write down how long each step takes. It is off until you turn it on.

To log everything, also what the keys in Rex do, create this empty file. Delete it to stop:

```sh
touch ~/.local/share/rex-annotate/trace.jsonl
```

To log a single command that you run yourself, set `REX_ANNOTATE_TRACE` to a file path:

```sh
REX_ANNOTATE_TRACE=/tmp/trace.jsonl rex-annotate list
```

Each step adds one line to the file:

```json
{"t":1798659866.5517,"cmd":"add","pid":35865,"event":"start","since_ms":0.0}
{"t":1798659866.5834,"cmd":"add","pid":35865,"event":"span","ms":31.3,"name":"rex session.view"}
{"t":1798659866.6617,"cmd":"add","pid":35865,"event":"span","ms":14.4,"name":"store"}
{"t":1798659866.6619,"cmd":"add","pid":35865,"event":"end","since_ms":110.2}
```

`t` is the time in Unix seconds, `ms` is how long a step took, and `since_ms` is the time since the command started. A `span` is a call to `rex`, a read of the clipboard, or a change to the store. The windows also log when they are drawn and when the selection shows. Delete the file, or unset the variable, to turn the log off.
