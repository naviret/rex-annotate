from rex_annotate.editor import TextBuffer


def test_typing_and_newlines():
    b = TextBuffer()
    b.insert("hello\rworld")
    assert b.text == "hello\nworld"
    b.backspace()
    b.home()
    b.backspace()
    assert b.text == "helloworl"


def test_word_and_line_kill():
    b = TextBuffer("one two three")
    b.delete_word()
    assert b.text == "one two "
    b.kill_to_start()
    assert b.text == ""


def test_cursor_moves_and_delete():
    b = TextBuffer("ab\ncd")
    b.up()
    b.end()
    b.delete()
    assert b.text == "abcd"
    b.left()
    b.left()
    b.right()
    assert (b.row, b.col) == (0, 1)


def test_wrapped_cursor():
    b = TextBuffer("abcdef")
    lines, row, col = b.wrapped(3)
    assert lines == ["abc", "def", ""] and (row, col) == (2, 0)
    b.home()
    assert b.wrapped(3)[1:] == (0, 0)
