from conftest import BLOCK, OTHER_BLOCK, SESSION
from rex_annotate import markdown


def doc():
    return {
        "session": {"id": SESSION, "label": "gentle-marsh"},
        "blocks": {
            BLOCK: {"label": "shell", "title": "", "cwd": "/h/u/projects/api", "window": {"label": "Window 1", "index": 1}},
            OTHER_BLOCK: {"label": "claude", "cwd": "/srv", "window": {"label": "review", "index": 2}},
        },
        "pending": [
            {"id": "a1", "block": BLOCK, "captured_at": "2026-12-19T10:00:00+00:00", "selection": "make test\nFAILED\n", "comment": "why?"},
            {"id": "a2", "block": OTHER_BLOCK, "captured_at": "2026-12-19T10:01:00+00:00", "selection": "x", "comment": "a\n\nb"},
            {"id": "a3", "block": BLOCK, "captured_at": "2026-12-19T10:02:00+00:00", "selection": "", "comment": "only a note"},
        ],
    }


def test_render_herdr_style_grouped_by_block():
    out = markdown.render(markdown.pending_items(doc()), home="/h/u")
    assert out == "\n".join([
        "## Annotations on terminal selections",
        "",
        "### Annotation 1 (gentle-marsh / tab 1 / 190cc8, ~/projects/api)",
        "Comment on:",
        "```",
        "make test",
        "FAILED",
        "```",
        "> why?",
        "",
        "### Annotation 2 (gentle-marsh / tab 1 / 190cc8, ~/projects/api)",
        "> only a note",
        "",
        "### Annotation 3 (gentle-marsh / review / claude, /srv)",
        "Comment on:",
        "```",
        "x",
        "```",
        "> a",
        ">",
        "> b",
    ])


def test_fence_grows_past_backticks():
    assert markdown.fence_for("plain") == "```"
    assert markdown.fence_for("a ```b``` c") == "````"
    assert markdown.fence_for("`````") == "``````"


def test_render_empty():
    assert markdown.render([]) == ""


def test_selection_without_comment():
    d = doc()
    d["pending"] = [dict(d["pending"][0], comment="")]
    out = markdown.render(markdown.pending_items(d), home="/h/u")
    assert out.endswith("```\nmake test\nFAILED\n```")


def test_collapse():
    text = "\n".join(str(i) for i in range(1, 41))
    assert markdown.collapse(text, 7) == ["1", "2", "3", "… +34 lines …", "38", "39", "40"]
    assert markdown.collapse("a\nb", 7) == ["a", "b"]
    assert markdown.collapse(text, 1) == ["1", "… +38 lines …", "40"]
