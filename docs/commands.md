# Command line

The `rex-annotate` program can do from a script what the keys do in Rex: add, list, change and paste annotations. An annotation is a piece of selected text, a comment, or both.

- [Before you start](#before-you-start)
- [add](#add), [list](#list), [render](#render), [paste](#paste)
- [edit](#edit), [delete](#delete), [clear](#clear), [restore-from-history](#restore-from-history)
- [annotate and manager](#annotate-and-manager)
- [move-to-history](#move-to-history)
- [path and rex-path](#path-and-rex-path)
- [Environment variables](#environment-variables), [Errors](#errors)

## Before you start

rexpkg links the program into `~/.local/bin`. If you installed it another way, it isn't on your `PATH`: it is in `~/.config/rex/plugins/rex-annotate/bin` if you downloaded a release, and in `bin` of the cloned folder if you built it. Add that folder to your `PATH` to run the examples:

```sh
PATH=~/.config/rex/plugins/rex-annotate/bin:$PATH
```

Most commands need the full ID of a session, and some need the full ID of a block, which is Rex's name for a pane. In a Rex pane, `rex whoami` prints both. The examples use these IDs:

```sh
session=session:01a25b89-ba6c-75d4-b01a-eea06f9f134e
tests=block:01a25b89-ba6c-7789-a541-dce7b2190cc8
claude=block:01a25b89-ba6c-7789-a541-dce7b258f87c
```

Every command takes `--data-dir DIR` to use another folder for the annotations. If you changed `data_dir` in the plugin's settings, pass the same folder here. `rex-annotate COMMAND --help` lists the options of a command.

## add

Adds a pending annotation and prints its ID.

```console
$ rex-annotate add --session $session --block $tests --selection "FAILED tests/test_api.py::test_login" --comment "Why does this fail only on CI?"
a1
$ echo "def login(user):" | rex-annotate add --session $session --block $tests --comment "Rename this to sign_in."
a2
```

| Option | What it does |
| --- | --- |
| `--session ID` | The session. Required |
| `--block ID` | The pane the text is from. Required |
| `--selection TEXT` | The selected text. Without it, `add` reads standard input |
| `--comment TEXT` | The comment. Empty by default |

`add` asks Rex for the names and the folder of the pane. If Rex doesn't answer, it saves the annotation with the IDs only.

## list

Lists the annotations of all sessions. Each line has the ID, the place, and the first line of the text and of the comment, cut to 60 characters.

```console
$ rex-annotate list
my-project  session:01a25b89-ba6c-75d4-b01a-eea06f9f134e
  a1  my-project / tab 1 / tests  "FAILED tests/test_api.py::test_login"  - Why does this fail only on CI?
  a2  my-project / tab 1 / tests  "def login(user):"  - Rename this to sign_in.
```

| Option | What it does |
| --- | --- |
| `--session ID` | List only this session |
| `--view pending` | List what isn't pasted yet. This is the default |
| `--view history` | List what was pasted, grouped by paste |
| `--json` | Print everything as JSON, with the whole text |

The JSON is an array with one object per session. Its fields are those of the [session file](development.md#the-session-file), without `version` and `next_id`, and with only `pending` or only `history`.

## render

Prints the pending annotations of a session as the Markdown that a paste would send. It changes nothing. If nothing is pending, it prints nothing.

````console
$ rex-annotate render --session $session
## Annotations on terminal selections

### Annotation 1 (my-project / tab 1 / tests, ~/src/api)
Comment on:
```
FAILED tests/test_api.py::test_login
```
> Why does this fail only on CI?

### Annotation 2 (my-project / tab 1 / tests, ~/src/api)
Comment on:
```
def login(user):
```
> Rename this to sign_in.
````

With `--json`, it prints an object with the Markdown in `text` and the annotation IDs in `ids`.

## edit

Replaces the comment of a pending annotation. It prints nothing.

```console
$ rex-annotate edit --session $session a2 --comment "Rename this to log_in."
```

## paste

Pastes the pending annotations of a session into a pane and moves them to history. With `--send`, it also presses Enter.

```console
$ rex-annotate paste --session $session --block $claude
Pasted 2 into my-project / tab 1 / claude.
$ rex-annotate paste --session $session --block $claude
No pending annotations in this session.
$ rex-annotate list --view history
my-project  session:01a25b89-ba6c-75d4-b01a-eea06f9f134e
  p3  Pasted 11:47:06 → my-project / tab 1 / claude (pasted only)
      a1  "FAILED tests/test_api.py::test_login"  - Why does this fail only on CI?
      a2  "def login(user):"  - Rename this to log_in.
```

A paste has an ID too, here `p3`. With `--send`, the history says `(pasted + Enter)`.

## restore-from-history

Moves annotations from history back to pending, and prints how many. Name the annotations with `--ids`, or a whole paste with `--paste`.

```console
$ rex-annotate restore-from-history --session $session --ids a1
1
$ rex-annotate restore-from-history --session $session --paste p3
1
```

The second command prints 1 because `a1` had already left the paste.

## delete

Deletes annotations, pending or in history, and prints how many. You can give several IDs.

```console
$ rex-annotate delete --session $session a2
1
```

## clear

Deletes the pending annotations of a session and prints how many. The history stays. `--window ID` or `--block ID` limits it to one window or one pane. A window is what the app calls a tab.

```console
$ rex-annotate clear --session $session --block $tests
1
```

## annotate and manager

Open the annotate window or the manager in the terminal you run them in. Both need a terminal.

```sh
rex-annotate annotate --session $session --block $tests
rex-annotate manager --session $session --block $claude
```

`annotate` shows the text on the clipboard and saves the comment for the pane in `--block`. In the manager, `p` pastes into the pane in `--block`. The keys are in the [README](../README.md#keys).

`annotate` asks Rex for the names of the pane, unless you give them with `--context`, as for `move-to-history`.

They draw in the pane you run them in, and give it back when you quit. The keys run them in a floating window instead.

## move-to-history

Moves pending annotations to history without pasting them. Use it when your own script pastes the text from `render --json`.

```console
$ rex-annotate move-to-history --session $session --block $claude --ids a1 a2 --context '{"session": {"label": "my-project"}, "block": {"label": "claude", "window": {"id": "window:01a25b89-ba8e-791c-86e2-7aa6e8b49aa3", "index": 1}}}'
{"into_name":"my-project / tab 1 / claude","moved":2}
```

| Option | What it does |
| --- | --- |
| `--session ID` | The session. Required |
| `--block ID` | The pane you pasted into. Required |
| `--ids ID...` | The annotations to move. Required |
| `--sent` | Record that Enter was pressed |
| `--context JSON` | The names to show in the history. Without it, the history shows a short block ID |

The context is an object with `session` (`label`) and `block` (`label`, `title`, `cwd`, and `window` with `id`, `label` and `index`). You can leave out any field.

## path and rex-path

`path` prints the file of a session, even if it doesn't exist yet. `rex-path` prints the `rex` command that the program uses.

```sh
rex-annotate path --session $session
rex-annotate rex-path
```

The file is named after the session ID, here `session_01a25b89-ba6c-75d4-b01a-eea06f9f134e.json`.

## Environment variables

| Variable | What it sets |
| --- | --- |
| `REX_ANNOTATE_DIR` | The folder for the annotations. `--data-dir` comes before it |
| `XDG_DATA_HOME` | Without `REX_ANNOTATE_DIR`, the folder is `$XDG_DATA_HOME/rex-annotate`. The default is `~/.local/share/rex-annotate` |
| `REX_ANNOTATE_REX` | The path of the `rex` command. Without it, the program looks in `$REX_BIN_DIR`, in `$PATH` and, on macOS, in the places where the Rex app keeps it |
| `REX_ANNOTATE_TRACE` | A file path. The program writes there how long each step took. See [The timing log](development.md#the-timing-log) |

## Errors

Errors go to standard error. The exit code is 0 if the command worked, 1 if it failed, and 2 if the arguments are wrong.

```console
$ rex-annotate edit --session $session a9 --comment "Too late"
rex-annotate: no pending annotation a9
$ echo $?
1
```
