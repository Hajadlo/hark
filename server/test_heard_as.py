"""Heard-as corrections applied before cleanup, and the guards on what cleanup returns."""
from heard_as import respell_heard_as
from spelling_guard import numbers_kept, terms_kept

HINTS = {"Mork": ["Morg", "morgue"], "Betboom": ["bad boom"], "ClickHouse": ["click house"],
         "subagent": ["sap agent"], "Wolt": ["vault"], "grimnir": ["Grim Nir"]}


def test_distinctive_heard_forms_become_the_term_with_their_endings():
    heard = "Morg said bad boom data in click house, use SAP agents and Grim, Nir. Morg's PR."
    assert respell_heard_as(heard, HINTS) == "Mork said Betboom data in ClickHouse, use subagents and grimnir. Mork's PR."


def test_english_heard_forms_stay_for_cleanup_to_judge():
    text = "The morgue and the bank vault."
    assert respell_heard_as(text, HINTS) == text


def test_cleanup_that_changes_a_number_is_caught():
    assert not numbers_kept("wait 90 seconds", "Wait 9,000 seconds.")
    assert not numbers_kept("odds 53.5 and 75%", "Odds 35.5 and 7,5%.")
    assert numbers_kept("it was 1000 and sixty six hundred", "It was 1,000 and 6600.")


def test_cleanup_that_breaks_a_glossary_term_is_caught():
    assert not terms_kept("flip into grafana", "Flip into Graf.", ["Grafana"])
    assert not terms_kept("query ClickHouse", "Query Click, House.", ["ClickHouse"])
    assert terms_kept("query clickhouse", "Query ClickHouse.", ["ClickHouse", "Grafana"])
