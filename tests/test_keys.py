import curses

from rex_annotate import tui
from rex_annotate.editor import TextBuffer


class FakeScr:
    """Feeds keys like get_wch; raises curses.error when a timed read finds nothing."""

    def __init__(self, *keys):
        self.keys = list(keys)
        self.delay = -1

    def timeout(self, ms):
        self.delay = ms

    def get_wch(self):
        if not self.keys:
            if self.delay >= 0:
                raise curses.error("no input")
            raise AssertionError("blocking read with no keys left")
        return self.keys.pop(0)


def test_lone_esc_still_cancels():
    scr = FakeScr("\x1b")
    assert tui.read_key(scr) == "\x1b"
    assert scr.delay == -1


def test_option_delete_is_word_backspace_not_esc():
    assert tui.read_key(FakeScr("\x1b", "\x7f")) == tui.META_BACKSPACE
    assert tui.read_key(FakeScr("\x1b", curses.KEY_BACKSPACE)) == tui.META_BACKSPACE


def test_option_arrows_and_forward_delete():
    assert tui.read_key(FakeScr("\x1b", "b")) == tui.META_LEFT
    assert tui.read_key(FakeScr("\x1b", "f")) == tui.META_RIGHT
    assert tui.read_key(FakeScr("\x1b", "d")) == tui.META_DELETE


def test_unknown_option_key_is_ignored():
    assert tui.read_key(FakeScr("\x1b", "x")) is None


def test_plain_keys_pass_through():
    assert tui.read_key(FakeScr("a")) == "a"
    assert tui.read_key(FakeScr(curses.KEY_LEFT)) == curses.KEY_LEFT


def test_meta_keys_edit_the_buffer():
    b = TextBuffer("one two three")
    assert tui._edit_key(b, tui.META_BACKSPACE)
    assert b.text == "one two "
    tui._edit_key(b, tui.META_LEFT)
    assert b.col == 4
    tui._edit_key(b, tui.META_DELETE)
    assert b.text == "one  "
    b.home()
    tui._edit_key(b, tui.META_RIGHT)
    assert b.col == 3


def test_meta_names_are_never_typed_as_text():
    b = TextBuffer("")
    tui._edit_key(b, tui.META_LEFT)
    assert b.text == ""


def test_manager_ignores_unknown_option_key():
    m = tui.Manager.__new__(tui.Manager)
    assert m.handle(None) is None
