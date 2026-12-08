"""Judge heard-as forms that are also English words, one focused question each.

`heard_as` replaces only forms that are not English words. A form such as
"vault" (Wolt) or "better" (bettor) can be meant literally, and the general
cleanup prompt rarely changes it: a 2026-12-08 replay fixed bettor 0 of 7 and
Wolt 2 of 11. Asked alone, "which word did the speaker mean here?", the same
model is reliable enough to act on when it is confident. On 210 labeled
past occurrences, a cut-off of 0.4 with each term's note fixed 25 of 26 Wolt,
15 of 15 for a company name and 11 of 25 bettor, and changed none of 127
literal uses of "better".
"""
import json
import logging
import math
import re
import urllib.request

from heard_as import distinctive

THRESHOLD = 0.4
WINDOW = 220
TIMEOUT = 5


def candidates(text, hints):
    """(start, end, heard, term) for each English-word heard form in `text`, left to right, not overlapping."""
    forms = {h.casefold(): term for term, heard in hints.items() for h in heard if h.split() and not distinctive(h)}
    if not forms:
        return []
    pattern = re.compile(r"(?<!\w)(" + "|".join(map(re.escape, sorted(forms, key=len, reverse=True))) + r")(?!\w)", re.I)
    return [(m.start(), m.end(), m.group(1), forms[m.group(1).casefold()]) for m in pattern.finditer(text)]


def question(text, start, end, term, context="", note=""):
    heard = text[start:end]
    window = text[max(0, start - WINDOW):start] + f"[[{heard}]]" + text[end:end + WINDOW]
    return ((context.strip() + "\n") if context.strip() else "") + (
        "A speech recognizer wrote this dictation; the word in [[double brackets]] may be misheard.\n\n"
        f"{window}\n\n"
        f"Which word did the speaker mean at [[{heard}]]?\n"
        f"A) {heard.lower()} (the ordinary word, exactly as written)\n"
        f"B) {term}" + (f" ({note})" if note else "") + "\n"
        f"Choose B only if the sentence clearly means {term}. Answer A or B.")


def probability(url, model, prompt):
    """P(B) from the first answer token's logprobs; None when the endpoint fails."""
    body = {"model": model, "temperature": 0, "max_tokens": 1, "logprobs": True, "top_logprobs": 10,
            "reasoning_effort": "none", "chat_template_kwargs": {"enable_thinking": False},
            "messages": [{"role": "user", "content": prompt}]}
    request = urllib.request.Request(url, json.dumps(body).encode(), {"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
            top = json.load(response)["choices"][0]["logprobs"]["content"][0]["top_logprobs"]
    except (OSError, ValueError, KeyError, IndexError, TypeError) as error:
        logging.warning("Look-alike judge failed; keeping the word: %s", error)
        return None
    logprob = {}
    for entry in top:
        logprob.setdefault(entry["token"].strip(), entry["logprob"])
    a, b = math.exp(logprob.get("A", -50)), math.exp(logprob.get("B", -50))
    return b / (a + b)


def judge_lookalikes(text, hints, url, model, context="", notes=None, ask=None):
    """`text` with each English-word heard form replaced by its term when the model is confident it was meant.

    `notes` maps a term to a short definition; the model only knows what an
    unfamiliar term (a company name, bettor) means from it.
    """
    ask = ask or probability
    out, last = [], 0
    for start, end, heard, term in candidates(text, hints):
        p = ask(url, model, question(text, start, end, term, context, (notes or {}).get(term, "")))
        out.append(text[last:start])
        out.append(term if p is not None and p >= THRESHOLD else heard)
        last = end
    return "".join(out) + text[last:]


def read_notes(path):
    """{term: definition} from `term: definition` lines; # comments and a missing file are fine."""
    try:
        lines = path.read_text(encoding="utf-8").splitlines()
    except FileNotFoundError:
        return {}
    pairs = (line.partition(": ") for line in lines if line.strip() and not line.lstrip().startswith("#"))
    return {term.strip(): note.strip() for term, _, note in pairs if note.strip()}
