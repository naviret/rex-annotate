"""A small multi-line text buffer for the comment box."""
from __future__ import annotations


class TextBuffer:
    def __init__(self, text: str = ""):
        self.lines = text.split("\n") if text else [""]
        self.row = len(self.lines) - 1
        self.col = len(self.lines[-1])

    @property
    def text(self) -> str:
        return "\n".join(self.lines)

    def insert(self, s: str) -> None:
        for ch in s.replace("\r\n", "\n").replace("\r", "\n"):
            if ch == "\n":
                self.newline()
            elif ch == "\t" or ch.isprintable():
                line = self.lines[self.row]
                self.lines[self.row] = line[: self.col] + ch + line[self.col:]
                self.col += 1

    def newline(self) -> None:
        line = self.lines[self.row]
        self.lines[self.row] = line[: self.col]
        self.lines.insert(self.row + 1, line[self.col:])
        self.row += 1
        self.col = 0

    def backspace(self) -> None:
        if self.col > 0:
            line = self.lines[self.row]
            self.lines[self.row] = line[: self.col - 1] + line[self.col:]
            self.col -= 1
        elif self.row > 0:
            prev = self.lines[self.row - 1]
            self.lines[self.row - 1] = prev + self.lines.pop(self.row)
            self.row -= 1
            self.col = len(prev)

    def delete(self) -> None:
        line = self.lines[self.row]
        if self.col < len(line):
            self.lines[self.row] = line[: self.col] + line[self.col + 1:]
        elif self.row + 1 < len(self.lines):
            self.lines[self.row] = line + self.lines.pop(self.row + 1)

    def delete_word(self) -> None:
        line = self.lines[self.row]
        i = self.col
        while i > 0 and line[i - 1] == " ":
            i -= 1
        while i > 0 and line[i - 1] != " ":
            i -= 1
        if i == self.col:
            self.backspace()
            return
        self.lines[self.row] = line[:i] + line[self.col:]
        self.col = i

    def delete_word_forward(self) -> None:
        line = self.lines[self.row]
        i = self.col
        while i < len(line) and line[i] == " ":
            i += 1
        while i < len(line) and line[i] != " ":
            i += 1
        if i == self.col:
            self.delete()
            return
        self.lines[self.row] = line[: self.col] + line[i:]

    def word_left(self) -> None:
        line = self.lines[self.row]
        if self.col == 0:
            self.left()
            return
        i = self.col
        while i > 0 and line[i - 1] == " ":
            i -= 1
        while i > 0 and line[i - 1] != " ":
            i -= 1
        self.col = i

    def word_right(self) -> None:
        line = self.lines[self.row]
        if self.col == len(line):
            self.right()
            return
        i = self.col
        while i < len(line) and line[i] == " ":
            i += 1
        while i < len(line) and line[i] != " ":
            i += 1
        self.col = i

    def kill_to_start(self) -> None:
        self.lines[self.row] = self.lines[self.row][self.col:]
        self.col = 0

    def left(self) -> None:
        if self.col > 0:
            self.col -= 1
        elif self.row > 0:
            self.row -= 1
            self.col = len(self.lines[self.row])

    def right(self) -> None:
        if self.col < len(self.lines[self.row]):
            self.col += 1
        elif self.row + 1 < len(self.lines):
            self.row += 1
            self.col = 0

    def up(self) -> None:
        if self.row > 0:
            self.row -= 1
            self.col = min(self.col, len(self.lines[self.row]))

    def down(self) -> None:
        if self.row + 1 < len(self.lines):
            self.row += 1
            self.col = min(self.col, len(self.lines[self.row]))

    def home(self) -> None:
        self.col = 0

    def end(self) -> None:
        self.col = len(self.lines[self.row])

    def wrapped(self, width: int) -> tuple[list[str], int, int]:
        """Lines wrapped to width, plus the cursor's (row, col) in them."""
        width = max(1, width)
        out, cur = [], (0, 0)
        for r, line in enumerate(self.lines):
            chunks = [line[i:i + width] for i in range(0, len(line), width)] or [""]
            if r == self.row:
                k = self.col // width
                if k >= len(chunks):
                    chunks.append("")
                cur = (len(out) + k, self.col - k * width)
            out.extend(chunks)
        return out, cur[0], cur[1]
