"""Czech names that Whisper spells the English or Polish way get Czech spelling."""
import pytest

from czech_names import czech_name_spelling


@pytest.mark.parametrize("heard, czech", [
    ("Please send the report to Lukasz Rimmel.", "Please send the report to Lukáš Rimmel."),
    ("Ask Tomasz Prochaska if it is fixed.", "Ask Tomáš Procházka if it is fixed."),
    ("Jiri and Ondrej met Vaclav.", "Jiří and Ondřej met Václav."),
    ("Krzysztof, Wojciech and Szymon Bartosz", "Kryštof, Vojtěch and Šimon Bartoš"),
    ("Tell Makai Kuchera and Katerina Novakova.", "Tell Makai Kučera and Kateřina Nováková."),
    ("Talk to Szebek about Jaroszak.", "Talk to Šebek about Jarošak."),
    ("Lukasz's PR, LUKASZ", "Lukáš's PR, LUKÁŠ"),
])
def test_polish_and_unaccented_czech_names_get_czech_spelling(heard, czech):
    assert czech_name_spelling(heard) == czech


@pytest.mark.parametrize("text", [
    "Sarah Walker and Michael Shaw reviewed the Czech version.",
    "Simon, Vera, Natalie, Rosalie, Wanda and Lucas met Thomas in Warsaw.",
    "Herzog and Schwarz use Kafka on Wednesday.",
    "the tomas lukasz words are lowercase",
    "Jak se máš, Lukáši? Řekni Tomášovi, že Šťastný přijde.",
])
def test_english_names_words_and_czech_text_stay(text):
    assert czech_name_spelling(text) == text


from czech_names import People, load_people

COLLEAGUES = People(["Tereza Hlatská", "David Lesník", "Michal Rybníček", "Jan Lošner", "Adam Kolíček",
                     "Tomas Vrhel", "Richard Šelnický", "Ondřej Žurba", "Richard Lošner", "Richard Ján Vojš",
                     "Karel Bíl", "Karel Hub", "Kuba Dvořák"])


def test_colleagues_names_take_their_slack_spelling():
    heard = ("There's Teresa Hlathska or Kuba Dvořák or David Lesnik, then Michal Rybniček, Jan Losner, "
             "Adam Kolicek, Tomáš Vrhel, Richard Shelnitzky, Ondřej Zurba and Richard Loshner.")
    assert czech_name_spelling(heard, COLLEAGUES) == (
        "There's Tereza Hlatská or Kuba Dvořák or David Lesník, then Michal Rybníček, Jan Lošner, "
        "Adam Kolíček, Tomáš Vrhel, Richard Šelnický, Ondřej Žurba and Richard Lošner.")


def test_english_words_need_the_colleagues_other_name_beside_them():
    # Bill sounds like Bíl and Teresa like Tereza, but neither stands beside that colleague's other name.
    text = "Bill Gates and Teresa May met Hub on Monday."
    assert czech_name_spelling(text, COLLEAGUES) == text


def test_surname_after_a_first_name_gets_czech_letters():
    assert czech_name_spelling("Ask Petr Shelnitzky and Martin Novakova.") == "Ask Petr Šelnický and Martin Nováková."
    assert czech_name_spelling("Shopify and Sharma use Kafka.") == "Shopify and Sharma use Kafka."


def test_people_file_is_optional_and_reread_when_changed(tmp_path):
    path = tmp_path / "people.txt"
    assert czech_name_spelling("Ask Jan Losner.", load_people(path)) == "Ask Jan Losner."
    path.write_text("# Slack names\nJan Lošner\nOTA\n", encoding="utf-8")
    assert czech_name_spelling("Ask Jan Losner.", load_people(path)) == "Ask Jan Lošner."
