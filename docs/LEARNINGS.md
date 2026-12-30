# Learnings

Things that surprised us while building rex-annotate, and what we changed because of them. Each heading is the lesson; the text under it tells what happened, why, and what the code does now. Read it before you work on this plugin or write your own for Rex. The README describes how the plugin works; this file explains why some parts look the way they do.

## Don't capture the output of a tool that leaves a child running

The manager's `c` key copies the pending Markdown to the clipboard with `clipboard.write`, which runs `pbcopy` on macOS and `wl-copy`, `xclip` or `xsel` on Linux. On a Mac it returned at once. In the headless Linux test, with Xvfb and `xclip`, the same call took exactly 3 seconds and then failed with a timeout, although the text had reached the clipboard.

The code ran the tool with `subprocess.run(argv, input=text, capture_output=True, timeout=3)`. `capture_output` connects stdout and stderr to pipes, and `run()` returns only once it has read both to end of file. X11 keeps no copy of the clipboard: the program that copied the text has to stay alive and hand it to every app that pastes. So `xclip` forks a child that owns the selection, and exits. The child inherits the write ends of both pipes, and a pipe reaches end of file only when every process holding a write end has closed it. As long as the child lives, which is until another app copies something, `run()` keeps waiting.

![Figure 1. xclip's child holds the output pipes open, so waiting for them never ends.](fig-rex-annotate-xclip-hang.png "Figure 1. xclip's child holds the output pipes open, so waiting for them never ends.")

_Figure 1. xclip's child holds the output pipes open, so waiting for them never ends._

`clipboard.write` now sends stdout and stderr to `/dev/null` and judges success by the exit code. The child still holds those descriptors, but nobody waits on `/dev/null`, so `run()` returns as soon as `xclip` itself exits. `pbcopy` never had the problem because it hands the text to the system pasteboard and leaves nothing running. `test_write_returns_while_a_child_keeps_serving` covers it with a stand-in tool that leaves a child behind. The same goes for any tool that detaches: if you need its output, stop reading when the process exits, not at end of file.

## In a terminal, Option keys arrive as ESC and then the key

In the annotate window, Option+Delete, which should delete the word before the cursor, closed the window and threw the comment away. A terminal has no Option modifier to send. With Option set to act as Meta, the usual setting, it sends ESC followed by the key: Option+Delete arrives as `ESC DEL` and Option+B as `ESC b`. The window took the ESC for Cancel.

`read_key` in `tui.py` now waits up to 50 ms after an ESC. If a key follows, the pair becomes an Option key: delete the word before the cursor, move a word left or right, or delete the word after it. If nothing follows, it was a real ESC. An Option key the window has no use for is ignored, so it can never cancel. `tests/test_keys.py` covers the cases. Arrow and function keys start with ESC too, so a terminal UI should never act on a lone ESC byte straight away.

## Wait for the app to copy the selection, and ask only clients that can

⌘A should show the text you had selected. The plugin asks the Rex app to copy the selection (the app's `pane.copy` action), and the annotate window then reads the clipboard. Sometimes the window showed the previous clipboard instead.

The first version queued the copy with `rex.client.queue`. Rex runs a queued client action only after the Lua action's `run` function returns, but `run` is also what opens the window, so the window could read the clipboard before the copy had happened. A 0.15 s sleep in the window papered over it: a guess, and a cost on every ⌘A.

The Lua module now calls `rex.call("client.perform", {client_id = ..., action = "pane.copy", timeout_ms = 3000})`, which sends the action to the app and waits for its answer, about 14 ms, before it opens the window. The sleep is gone. Note that `rex.client.perform` is not a function in Lua; you go through `rex.call`. Waiting also makes the plugin behave the same whether or not Rex's Copy on Selection is on. Keep `rex.client.queue` for actions whose timing doesn't matter.

Waiting brought its own trap, because not every client can copy. In Rex, anything connected to the server is a client: the app, and also every `rex` command while it runs. The action asks whichever client started it. In the headless Linux test that is `rex do`, a CLI client with no screen and nothing selected. It doesn't offer `pane.copy` and never answers, so the action waited out the full 3 s timeout before opening the window. The Lua module now first asks `client.inspect` which actions the client offers, and asks for the copy only when `pane.copy` is among them. Otherwise it skips the copy, and the window shows whatever is already on the clipboard. Started from the CLI, ⌘A's action now takes 88 ms.

## Make Rex calls from Lua, not by starting `rex` processes

⌘A took 564 ms from the key press until the selection showed, and ⇧⌘S took 142 ms until the text was in the pane. The timing log showed that most of it was the Python CLI running `rex api call` for each lookup: where the pane is, its title and directory, and the paste itself. Each call starts a process and connects to the server, about 33 to 40 ms a time.

Actions in `init.lua` already run inside the Rex server, where `rex.call`, `rex.block.call` and `rex.session.*` reach it directly. The Lua module now makes every Rex call itself and hands the CLI what it needs: `--context` with the session, window and block names for the annotate window, and `render --json` and `move-to-history` around a paste it sends with `block.event`. The CLI makes no Rex calls on these paths. ⌘A now shows the selection after 230 ms and ⇧⌘S pastes after 88 ms, most of which is Python starting.

## Programs started from an action don't see a Rex terminal's PATH

Commands started from an action with `rex.exec` couldn't find the `rex` CLI, although `rex` worked in every Rex terminal. Rex terminals put the CLI first on PATH and set `REX_BIN_DIR`, but `rex.exec` runs programs with the server's own environment, which has neither. macOS adds a second trap: its filesystem ignores case, so looking for `rex` in the app bundle's folder finds the app's own `Rex` binary, and running that opens the GUI.

`find_rex` in `rexcli.py` tries `$REX_ANNOTATE_REX`, then `$REX_BIN_DIR` and PATH, then on macOS the CLI of the server the app runs and the copy inside the app. It accepts only a file named exactly `rex`.

## Only real key presses run the app's key bindings

The end-to-end test needs ⌘A, ⌘S, ⇧⌘S and ⇧⌘A to run the plugin's actions the way a person's key presses do. Sending them with `pane.send_key` or `client.key` typed into the pane but never ran a binding, because those deliver input straight to a pane, past the app's bindings. Key presses from AppleScript did nothing at first either. They go to whatever is in front, and the Rex window was on another Space; later, an open Rex Settings window took the keys.

`tests/integration/app/run.py` brings Rex to the front with `open -a Rex`, checks through System Events that the front window isn't Settings, and posts real key events from Python with CoreGraphics (`CGEventPost`). That also keeps the timings honest: `osascript` takes 100 to 260 ms to start, and with it every step that `--measure` reported looked that much slower. The terminal running the test needs Accessibility access to post the keys, and Automation access for System Events.
