"""A window of the Rust rex-annotate, running in a pseudo-terminal."""
import fcntl
import os
import pty
import re
import select
import struct
import subprocess
import termios
import time

# How long to wait for something that should happen, for a busy machine.
DEADLINE = 30
ENTER_ALTERNATE_SCREEN, LEAVE_ALTERNATE_SCREEN = b"\x1b[?1049h", b"\x1b[?1049l"
ENABLE_BRACKETED_PASTE, DISABLE_BRACKETED_PASTE = b"\x1b[?2004h", b"\x1b[?2004l"
ESC, DELETE, CTRL_C, CTRL_R, CTRL_S = b"\x1b", b"\x7f", b"\x03", b"\x12", b"\x13"
ROWS, COLUMNS = 24, 80
# An escape sequence (its parameters and final letter), or one character of text.
PIECE = re.compile(r"\x1b\[([0-?]*)([@-~])|\x1b[78]|(.)", re.S)


class Window:
    """A command running in a terminal of its own."""

    def __init__(self, argv, env):
        self.primary, self.secondary = pty.openpty()
        fcntl.ioctl(self.secondary, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))
        self.modes = termios.tcgetattr(self.secondary)
        self.output = b""
        self.process = subprocess.Popen(argv, env=env, stdin=self.secondary, stdout=self.secondary,
                                        stderr=self.secondary, start_new_session=True)

    def read(self, timeout):
        """Add what the window writes within `timeout` to `output`. False if there is nothing."""
        if not select.select([self.primary], [], [], timeout)[0]:
            return False
        self.output += os.read(self.primary, 65536)
        return True

    def screen(self):
        """The text on the screen: what was drawn, where the cursor was moved to for it."""
        rows = [[" "] * COLUMNS for _ in range(ROWS)]
        row = column = 0
        for parameters, final, character in PIECE.findall(self.output.decode("utf-8", "replace")):
            if final == "H":
                row, column = (int(n) - 1 for n in (parameters or "1;1").split(";"))
            elif final == "J":
                rows = [[" "] * COLUMNS for _ in range(ROWS)]
            elif character and row < ROWS and column < COLUMNS:
                rows[row][column] = character
                column += 1
        return "\n".join("".join(r).rstrip() for r in rows)

    def wait_for(self, text):
        """Wait until `text` is on the screen."""
        end = time.monotonic() + DEADLINE
        while text not in self.screen():
            assert time.monotonic() < end, f"no {text!r} on the screen:\n{self.screen()}"
            if not self.read(0.05):
                assert self.process.poll() is None, f"exited without {text!r}: {self.output!r}"

    def send(self, keys, shows=None):
        """Type `keys`, and wait until `shows` is on the screen."""
        os.write(self.primary, keys)
        if shows:
            self.wait_for(shows)

    def wait_for_exit(self):
        """Wait for a normal exit that leaves the terminal as it was."""
        end = time.monotonic() + DEADLINE
        while self.process.poll() is None:
            assert time.monotonic() < end, f"still running: {self.output!r}"
            self.read(0.01)
        while self.read(0):
            pass
        assert self.process.returncode == 0, self.output
        assert termios.tcgetattr(self.secondary) == self.modes
        for on, off in [(ENTER_ALTERNATE_SCREEN, LEAVE_ALTERNATE_SCREEN),
                        (ENABLE_BRACKETED_PASTE, DISABLE_BRACKETED_PASTE)]:
            assert self.output.count(on) == self.output.count(off) == 1
            assert self.output.index(on) < self.output.index(off)

    def close(self):
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait()
        os.close(self.primary)
        os.close(self.secondary)
