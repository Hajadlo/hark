"""Apply the glossary's heard-as corrections before cleanup.

The cleanup model applies them unreliably (a 2026-12-08 replay of 312
mishearings: Morg -> Mork 2 of 9, Wolt 0 of 6). A heard form that is a phrase
or not an English word (Morg, gum dome, tail scale) is replaced here, exactly.
A heard form that is an English word (vault, soul, threat) stays with cleanup,
which can judge from context whether the word was meant.
"""
from functools import lru_cache
import re

from czech_names import ENGLISH_WORDS


def common_english(path='/usr/share/hunspell/en_US.dic'):
    """Stems of everyday English words; /usr/share/dict also lists rare ones such as morg."""
    try:
        with open(path, encoding='utf-8', errors='ignore') as file:
            return frozenset(line.split('/')[0].strip().casefold() for line in file)
    except OSError:
        return ENGLISH_WORDS


COMMON_ENGLISH = common_english()


def english(word):
    word = word.casefold()
    return any(word.endswith(end) and word[:len(word) - len(end)] in COMMON_ENGLISH
               for end in ('', 's', 'es', 'ed', 'ing', "'s"))


def distinctive(heard):
    words = heard.split()
    return len(words) > 1 or not english(words[0])


@lru_cache(maxsize=4)
def _pattern(hints):
    """One regex for every distinctive heard form, longest first, and the term each one maps to."""
    forms = sorted(((h, term) for term, heard in hints for h in heard if h.split() and distinctive(h)),
                   key=lambda pair: -len(pair[0]))
    if not forms:
        return None, {}
    terms = {' '.join(h.casefold().split()): term for h, term in forms}
    alternatives = '|'.join(r'[\s,-]+'.join(map(re.escape, h.split())) for h, _ in forms)
    return re.compile(rf"(?<!\w)({alternatives})(s|'s|’s)?(?!\w)", re.I), terms


def respell_heard_as(text, hints):
    """`Term` for each distinctive heard-as form in `text`; a plural or possessive ending is kept."""
    pattern, terms = _pattern(tuple((term, tuple(heard)) for term, heard in hints.items()))
    if pattern is None:
        return text
    key = lambda heard: ' '.join(re.split(r'[\s,-]+', heard.casefold()))
    return pattern.sub(lambda m: terms[key(m.group(1))] + (m.group(2) or ''), text)
