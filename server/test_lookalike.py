"""English-word heard forms are judged one at a time; only a confident answer changes the word."""
from lookalike import judge_lookalikes, read_notes

HINTS = {"Wolt": ["vault", "Wolt Market"], "bettors": ["betters"], "bettor": ["better"], "Mork": ["Morg"]}


def answering(**p_by_word):
    asked = []
    def ask(url, model, prompt):
        word = prompt.split("speaker mean at [[", 1)[1].split("]]", 1)[0]
        asked.append(word)
        return p_by_word.get(word.casefold())
    return ask, asked


def test_confident_answers_replace_and_unsure_ones_keep_the_word():
    ask, asked = answering(vault=0.97, betters=0.9, better=0.1)
    text = "Order on vault, the betters there bet better."
    assert judge_lookalikes(text, HINTS, "url", "model", ask=ask) == "Order on Wolt, the bettors there bet better."
    assert asked == ["vault", "betters", "better"]


def test_a_failed_question_keeps_the_word():
    ask, _ = answering()
    assert judge_lookalikes("Put it in the vault.", HINTS, "url", "model", ask=ask) == "Put it in the vault."


def test_only_english_single_words_are_asked_about():
    ask, asked = answering(vault=1.0)
    assert judge_lookalikes("Morg and Wolt Market, no vaults.", HINTS, "url", "model", ask=ask) == "Morg and Wolt Market, no vaults."
    assert asked == []


def test_the_question_shows_the_word_in_its_sentence_and_the_speaker_context():
    prompts = []
    judge_lookalikes("I think the better types matter.", HINTS, "url", "model", context="Works in betting.",
                     ask=lambda url, model, prompt: prompts.append(prompt))
    assert prompts[0].startswith("Works in betting.\n")
    assert "I think the [[better]] types matter." in prompts[0]
    assert "B) bettor" in prompts[0]


def test_the_asked_term_carries_its_note_and_no_other_term_does(tmp_path):
    notes_file = tmp_path / "term-notes.txt"
    notes_file.write_text("# what terms mean\nbettor: a person who places bets\nWolt: the food delivery app\n")
    prompts = []
    judge_lookalikes("The better types.", HINTS, "url", "model", notes=read_notes(notes_file),
                     ask=lambda url, model, prompt: prompts.append(prompt))
    assert "B) bettor (a person who places bets)" in prompts[0]
    assert "delivery" not in prompts[0]
    assert read_notes(tmp_path / "missing.txt") == {}
