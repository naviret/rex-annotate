import os
import sys

import pytest

from conftest import ROOT

sys.path.insert(0, os.path.join(ROOT, "tests", "fixtures"))
import make_store_fixtures  # noqa: E402

COMMITTED = os.path.join(ROOT, "tests", "fixtures", "store")


@pytest.mark.parametrize("name", ["scenario-expected.json", "scenario-results.json", "extra-fields.json"])
def test_committed_store_fixture_is_current(tmp_path, name):
    make_store_fixtures.make(str(tmp_path))
    with open(tmp_path / name, "rb") as made, open(os.path.join(COMMITTED, name), "rb") as committed:
        assert made.read() == committed.read(), "run python3 tests/fixtures/make_store_fixtures.py and commit the result"
