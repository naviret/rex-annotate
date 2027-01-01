# Learnings

Things that surprised us while building rex-annotate, and what the code does because of them. Each heading is the lesson. Read this before you work on the plugin or write your own for Rex. [development.md](development.md) describes how the plugin is built.

- [Don't capture the output of a tool that leaves a child running](#dont-capture-the-output-of-a-tool-that-leaves-a-child-running)
- [In a terminal, Option keys arrive as ESC and then the key](#in-a-terminal-option-keys-arrive-as-esc-and-then-the-key)
- [Wait for the app to copy the selection, and ask only clients that can](#wait-for-the-app-to-copy-the-selection-and-ask-only-clients-that-can)
- [Make Rex calls from Lua, not by starting `rex` processes](#make-rex-calls-from-lua-not-by-starting-rex-processes)
- [Programs started from an action don't see a Rex terminal's PATH](#programs-started-from-an-action-dont-see-a-rex-terminals-path)
- [Only real key presses run the app's key bindings](#only-real-key-presses-run-the-apps-key-bindings)

## Don't capture the output of a tool that leaves a child running

The manager's `c` key copies the pending Markdown with `clipboard::write` in `src/system/clipboard.rs`. It runs `pbcopy` on macOS, and `wl-copy`, `xclip` or `xsel` on Linux. If it captured the output of `xclip`, each copy would take 3 seconds and then fail with a timeout, although the text had reached the clipboard.

The reason is that X11 keeps no copy of the clipboard. The program that copied the text has to stay alive and hand it to every app that pastes. So `xclip` starts a child that owns the selection, and exits. The child inherits the output pipe, and a pipe ends only when every process that can write to it has closed it. The child lives until another app copies something, and until then the pipe doesn't end.

![Figure 1. xclip's child holds an output pipe open, so waiting for its end times out.](fig-rex-annotate-xclip-hang.png "Figure 1. xclip's child holds an output pipe open, so waiting for its end times out.")

_Figure 1. xclip's child holds an output pipe open, so waiting for its end times out._

`clipboard::write` therefore sends stdout and stderr to `/dev/null` and judges success by the exit code. The child still holds those, but nobody waits for `/dev/null`, so `process::run` returns as soon as `xclip` itself exits. `pbcopy` doesn't have the problem, because it hands the text to the system and leaves nothing running. The test `write_returns_while_a_child_keeps_serving` in `src/system/clipboard/tests.rs` uses a stand-in tool that leaves a child behind.

The child also has to outlive the terminal it was started in. Closing a terminal ends the programs in its foreground process group, so each clipboard tool gets a process group of its own. The test for that is `copied_text_outlives_the_terminal`.

The same goes for any tool that leaves a child running. If you need its output, stop reading when the tool exits, not when the pipe ends.

## In a terminal, Option keys arrive as ESC and then the key

A window that closes on Esc can also close on Option+Delete, and lose the comment you typed. A terminal has no Option key to report. When Option is set to send Alt, the terminal sends ESC and then the key: Option+Delete arrives as `ESC DEL`, and Option+B as `ESC b`. If the two bytes arrive in separate reads, crossterm, the library that reads the keys, reports Esc and then Backspace.

`EventReader` in `src/windows/terminal.rs` waits up to 50 ms after an Esc. If a key follows, the two become one key with Option. If nothing follows, it was the Esc key. An Option key that a window has no use for does nothing, so it can never cancel. `src/windows/terminal/tests.rs` covers the cases, and `test_delete_then_save` in `tests/test_annotate_window.py` checks Option+Delete in a real window.

Arrow keys start with ESC too, so a terminal program should never act on an ESC byte straight away.

## Wait for the app to copy the selection, and ask only clients that can

⌘A should show the text you selected. The plugin asks the Rex app to copy the selection, with the app's `pane.copy` action, and the annotate window then reads the clipboard. The window must not read it before the app has copied, or it shows what was on the clipboard before.

`rex.client.queue` can't guarantee that. Rex runs a queued client action only after the Lua action's `run` function returns, and `run` is also what opens the window. So `copy_selection` in `lua/rex-annotate/init.lua` calls `rex.call("client.perform", { client_id = ..., action = "pane.copy", timeout_ms = 3000 })`, which waits until the app has answered. `rex.client.perform` is not a function in Lua, so it has to go through `rex.call`. Use `rex.client.queue` for actions whose timing doesn't matter. Because the plugin copies by itself, it works the same whether or not Rex's **Copy on selection** is on.

Waiting has a trap of its own, because not every client can copy. In Rex, everything connected to the server is a client: the app, and also each `rex` command while it runs. An action started with `rex do` has a client without a screen or a selection. It doesn't offer `pane.copy` and never answers, so the action would wait the full 3 seconds. `can_copy` therefore asks `client.inspect` first which actions the client offers. Without `pane.copy`, the plugin skips the copy, and the window shows what is on the clipboard.

## Make Rex calls from Lua, not by starting `rex` processes

A call to Rex with `rex api call` starts a process that connects to the server. That takes 31 to 36 ms each time, measured on a Mac. The annotate window needs several: the names of the session and the pane, its title, and its folder. A paste needs more.

Actions in `init.lua` already run inside the Rex server, where `rex.call`, `rex.block.call` and `rex.session` reach it directly. So the Lua module makes every Rex call on these paths, and gives the program what it needs. For ⌘A it passes the names with `--context`. For a paste it gets the text from `render --json`, sends it with `block.event`, and records it with `move-to-history`. The program doesn't start `rex` at all here.

These are the medians of 5 runs in the Rex app on a Mac, from `mise run integration:app:measure`:

| From | To | Time |
| --- | --- | --- |
| ⌘A | The window is open | 85 ms |
| ⌘A | The selection shows | 168 ms |
| ⇧⌘S | The text is in the pane | 94 ms |

Inside the annotate window, the selection shows 24 ms after the program starts, and 22 ms of that is reading the clipboard. Writing the store takes 6 ms.

The manager and the commands you run yourself have no Lua around them, so they use the `rex` command.

## Programs started from an action don't see a Rex terminal's PATH

In a Rex terminal, `rex` is on `PATH`, and `REX_BIN_DIR` names its folder. A program that an action starts with `rex.exec` has neither, because it gets the environment of the server. A program that works in every Rex terminal can still fail to find `rex` there.

macOS adds a second trap. Its filesystem usually ignores case, so a search for `rex` in the app's own folder finds the app's program, `Rex`, and running that opens the app.

`find_rex` in `src/system/rex.rs` tries `$REX_ANNOTATE_REX` first. If that isn't set, it tries `$REX_BIN_DIR` and `PATH`, and then on macOS the server that the app runs and the copy inside the app. It accepts only a file named exactly `rex`.

## Only real key presses run the app's key bindings

The app test has to run the plugin's actions the way a person does, with ⌘A, ⌘S, ⇧⌘S and ⇧⌘A. `pane.send_key` and `client.key` can't do that. They deliver a key straight to a pane, past the app's key bindings.

A real key press goes to whatever is in front, which can be another app or Rex's own Settings window. So `tests/integration/app/run.py` brings Rex to the front with `open -a Rex` and checks through System Events that its front window isn't Settings. Then it posts key events with CoreGraphics (`CGEventPost`). It doesn't use `osascript` for the keys, because `osascript` takes about 140 ms to start, and that would count in every measurement.

The terminal that runs the test needs Accessibility access to post the keys, and Automation access for System Events.
