<p align="center"><img src="docs/logo.svg" alt="rex-annotate" width="720"></p>

<p align="center"><b>Comment on terminal output. Send it to your agent.</b></p>

<p align="center">
  <a href="https://github.com/naviret/rex-annotate/actions/workflows/ci.yml"><img src="https://github.com/naviret/rex-annotate/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/naviret/rex-annotate/releases/latest"><img src="https://img.shields.io/github/v/release/naviret/rex-annotate" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/naviret/rex-annotate" alt="License"></a>
</p>

![Comments are added to a failing test in one pane and to a line of code in another. The manager lists both, and ⌘S in a third pane sends them to a coding agent as one message.](docs/demo.gif)

rex-annotate is a plugin for the [Rex](https://www.superlogical.com/rex/) terminal. Select output in any pane, comment on it, and send all your comments to your coding agent as one message, each with the text it's about.

<p align="center">
  <a href="#how-to-use">How to use</a> •
  <a href="#installation">Installation</a> •
  <a href="#keys">Keys</a> •
  <a href="#configuration">Configuration</a> •
  <a href="#faq">FAQ</a> •
  <a href="#documentation">Documentation</a>
</p>

## How to use

1. **Select some output** in any pane and press **⌘A**. A window opens with the text you selected.
2. **Type a comment** and press **⌘S** to save it. Esc closes the window without saving.
3. **Repeat** in any pane or tab of the same Rex session. Your comments wait until you send them.
4. **Go to your coding agent's pane** and press **⌘S**. All your comments are pasted as one message and sent to the agent. To read or change the message first, press **⇧⌘S**, which pastes without sending.
5. **Press ⇧⌘A** to open the manager. There you can edit, delete or copy your comments before you send them.

This is the message from the demo. Each comment comes with the text it's about, and the pane and folder it came from:

````markdown
## Annotations on terminal selections

### Annotation 1 (my-project / tab 1 / tests, /private/tmp/my-project)
Comment on:
```
tests/test_api.py::test_login FAILED
```
> Why does this fail only on CI?

### Annotation 2 (my-project / tab 1 / code, /private/tmp/my-project)
Comment on:
```
TIMEOUT = 30
```
> Make this limit a setting.
````

A pane or tab shows the name you gave it, and otherwise a pane shows its title and a tab its number.

> [!TIP]
> Sent them to the wrong pane? Press **⇧⌘A**, then **Tab** to switch to History, and **r** on that paste. Its comments go back to Pending, ready to send again. This doesn't remove the message from the pane you pasted it into.

## Installation

You need Rex on macOS 15 or later, or on Linux with `wl-clipboard`, `xclip` or `xsel`. It doesn't work yet when your Mac is connected to a Rex server on another machine.

Install it with [rexpkg](https://github.com/bedirhangull/rexpkg), a community tool for Rex plugins:

```sh
rexpkg install rex-annotate
```

<details>
<summary>Download a release instead</summary>

These commands download the latest release for your machine, check it, and unpack it into Rex's config folder. If your `init.lua` is in another folder, change the first line.

```sh
config=~/.config/rex
archive=rex-annotate-$(uname -sm | tr 'A-Z ' 'a-z-' | sed 's/x86_64/amd64/; s/aarch64/arm64/').tar.gz
url=https://github.com/naviret/rex-annotate/releases/latest/download
(
  set -e
  mkdir -p "$config/plugins"
  cd "$(mktemp -d)"
  curl -fsSL -O "$url/$archive" -O "$url/SHA256SUMS"
  grep " $archive\$" SHA256SUMS | shasum -a 256 -c -
  tar -xzf "$archive" -C "$config/plugins"
  ln -sfn "$config/plugins/rex-annotate/lua/rex-annotate" "$config/rex-annotate"
)
```

If your Linux has no `shasum`, use `sha256sum -c -` in its place.

Add this line to `init.lua`:

```lua
require("rex-annotate").setup{}
```

Then check the config and load it:

```sh
rex config check
rex config reload
```

</details>

<details>
<summary>Build from source</summary>

This needs [Rust](https://rustup.rs) 1.89 or later.

```sh
git clone https://github.com/naviret/rex-annotate
cd rex-annotate
./install.sh --enable
```

`--enable` adds the line to `init.lua`, after making a backup, and reloads the config. Without it, the script prints the line for you to add. Keep the folder: Rex loads the plugin from it.

</details>

> [!NOTE]
> The plugin uses ⌘A and ⇧⌘S, which Rex uses for Select All and Toggle Toolbar Layout. To keep those, [choose other keys](#configuration).

## Keys

| Key | What it does |
| --- | --- |
| ⌘A | Comment on the selected text |
| ⌘S | Send all your comments to this pane |
| ⇧⌘S | Paste your comments without sending |
| ⇧⌘A | Open the manager |

They're also in the command palette, under Annotate.

<details>
<summary>In the annotate window</summary>

| Key | What it does |
| --- | --- |
| ⌘S or Ctrl+S | Save |
| Esc or Ctrl+C | Close without saving. If you typed a comment, press it twice |
| Enter | New line |
| Ctrl+R | Read the clipboard again |
| ⌥← ⌥→ | Move by a word |
| ⌥⌫ or Ctrl+W | Delete the word before the cursor |
| Ctrl+U | Delete to the start of the line |
| Ctrl+Z | Undo |

If the ⌥ keys type special characters, set **Option key** to send Alt in Rex's settings, under Terminal > Keyboard.

</details>

<details>
<summary>In the manager</summary>

**Pending** has the comments you haven't sent yet, and **History** the ones you have.

| Key | What it does |
| --- | --- |
| ↑ ↓ or j k | Move |
| ← → or h l | Close or open a group |
| Tab | Switch between Pending and History |
| e or Enter | Edit a comment. ⌘S saves, Esc cancels |
| Space | Mark or unmark a comment or a group |
| p | Paste the marked comments, or the one under the cursor, into the pane you opened the manager from |
| d | Delete a comment at once, or a group after you confirm |
| x | Delete the marked comments, after you confirm |
| y | Copy a comment or a group as Markdown |
| c | Copy all pending comments of this session |
| C | Copy them and move them to History |
| r | In History, move a comment or a whole paste back to Pending |
| ! | Show errors, if there are any |
| q or Esc | Close |

</details>

## Configuration

All settings are optional. Where they go depends on how you installed the plugin:

- **With rexpkg:** in `~/.config/rex/rexpkg/options.lua`, in the `["rex-annotate"]` entry that rexpkg added
- **Otherwise:** in the braces of the `setup` line in `~/.config/rex/init.lua`

Run `rex config reload` after a change. For example, this gives ⌘A and ⇧⌘S back to Rex, and uses ⌥⌘A and ⌥⌘S instead:

```lua
-- With rexpkg, in rexpkg/options.lua
return {
  ["rex-annotate"] = {
    keys = { annotate = "alt+cmd+a", paste = "alt+cmd+s" },
  },
}
```

```lua
-- Otherwise, in init.lua
require("rex-annotate").setup{
  keys = { annotate = "alt+cmd+a", paste = "alt+cmd+s" },
}
```

| Setting | Default | What it sets |
| --- | --- | --- |
| `keys.annotate` | `"cmd+a"` | Key to comment on the selection |
| `keys.send` | `"cmd+s"` | Key to send your comments. It also saves in the plugin's windows |
| `keys.paste` | `"cmd+shift+s"` | Key to paste without sending |
| `keys.manager` | `"cmd+shift+a"` | Key to open the manager |
| `data_dir` | `~/.local/share/rex-annotate` | Folder for your comments |
| `bounds.annotate` | `{ 0.15, 0.15, 0.7, 0.6 }` | Where the annotate window opens: left, top, width and height, as fractions of the tab |
| `bounds.manager` | `{ 0.06, 0.06, 0.88, 0.88 }` | The same for the manager |

To turn a key off, set it to `false`.

## FAQ

### Where are my comments stored?

In `~/.local/share/rex-annotate`, one file per Rex session. They're plain text and stay on your machine. To use another folder, set [`data_dir`](#configuration).

### Does it change my clipboard?

Yes. ⌘A copies the selected text, so it replaces what was on your clipboard.

### Does it work with a Rex server on another machine?

Not yet. The plugin runs on the server's machine and reads the clipboard there, so text you select on your Mac doesn't reach it.

### How do I update rex-annotate?

- **With rexpkg:** run `rexpkg update rex-annotate`.
- **From a release:** run the download commands again, then `rex config reload`.
- **From source:** run `git pull` and `./install.sh` in the folder, then `rex config reload`.

### macOS says rex-annotate can't be opened

That happens when you download the archive with a browser. To allow it, run:

```sh
xattr -dr com.apple.quarantine ~/.config/rex/plugins/rex-annotate
```

### How do I remove rex-annotate?

With rexpkg, run `rexpkg remove rex-annotate`. Otherwise, take the `require` line out of `init.lua`, run `rex config reload`, and delete these:

| What | When it is there |
| --- | --- |
| `~/.config/rex/rex-annotate` | Always. It is a link |
| `~/.config/rex/plugins/rex-annotate` | If you downloaded a release |
| The cloned folder | If you built from source |
| `~/.config/rex/init.lua.bak-*` | If you used `./install.sh --enable` |

Either way, your comments stay in `~/.local/share/rex-annotate`. Delete that folder too if you don't need them.

## Documentation

- [Command line](docs/commands.md): add, list and send comments from your own scripts.
- [Development](docs/development.md): build and test the plugin, and find your way around the code.
- [Learnings](docs/LEARNINGS.md): what surprised us about Rex, clipboards and terminals.

## License

[MIT](LICENSE)
