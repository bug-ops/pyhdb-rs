"""The database option in the comparison notebook's `parse_hana_url` (#618)."""

from __future__ import annotations

import pytest
from test_acceptance_607_examples import parse_hana_url


@pytest.mark.parametrize(
    ("query", "database"), [("db=TENANT", "TENANT"), ("db=FIRST&db=LAST", "LAST")]
)
def test_database_option_is_passed_on_and_the_last_one_wins(query: str, database: str) -> None:
    assert parse_hana_url(f"hdbsqls://u:p@h:39013?{query}")["databaseName"] == database
