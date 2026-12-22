import os
import sys

import pytest

from conftest import ROOT

sys.path.insert(0, os.path.join(ROOT, "tests", "fixtures"))
import make_fixtures  # noqa: E402

COMMITTED = os.path.join(ROOT, "tests", "fixtures")
FILES = [
    "store/scenario-expected.json",
    "store/scenario-results.json",
    "store/extra-fields.json",
    "markdown/scenario.md",
    "markdown/mixed-input.json",
    "markdown/mixed.md",
    "names/cases.json",
]


@pytest.fixture(scope="module")
def made(tmp_path_factory):
    out = tmp_path_factory.mktemp("fixtures")
    make_fixtures.make(str(out))
    return out


@pytest.mark.parametrize("name", FILES)
def test_committed_fixture_is_current(made, name):
    with open(made / name, "rb") as new, open(os.path.join(COMMITTED, name), "rb") as committed:
        assert new.read() == committed.read(), "run python3 tests/fixtures/make_fixtures.py and commit the result"
