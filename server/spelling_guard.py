"""Restore lost word accents without undoing glossary, punctuation or filler edits."""
from collections import Counter, defaultdict
from difflib import SequenceMatcher
import re
import unicodedata


def _fold(word):
    return ''.join(c for c in unicodedata.normalize('NFD',word.casefold()) if not unicodedata.combining(c))


def _accents(word):
    return {i:c for i,c in enumerate(word.casefold()) if any(unicodedata.combining(d) for d in unicodedata.normalize('NFD',c))}


def _casing(source,target):
    if len(source)==len(target):
        return ''.join(c.upper() if t.isupper() else c.lower() for c,t in zip(source,target))
    if target.isupper():return source.upper()
    if target.istitle():return source.capitalize()
    if target.islower():return source.lower()
    return source


def restore_diacritics(raw, cleaned):
    """Return repaired cleanup, or None if the matching source word is ambiguous."""
    before=list(re.finditer(r'[^\W_]+',unicodedata.normalize('NFC',raw)))
    cleaned=unicodedata.normalize('NFC',cleaned)
    after=list(re.finditer(r'[^\W_]+',cleaned))
    old_keys=[_fold(w.group()) for w in before]
    # Only a raw š may acquire an sh alias. Plain English cash must never
    # collapse to cas and accidentally match Czech čas.
    aliases=[_fold(w.group().casefold().replace('š','sh')) for w in before]
    new_keys=[_fold(w.group()) for w in after]
    variants=defaultdict(set)
    old_counts=Counter()
    for w,key,alias in zip(before,old_keys,aliases):
        for k in {key,alias}:
            variants[k].add(w.group().casefold())
            old_counts[k]+=1
    new_counts=Counter(new_keys)
    repairs=[]
    used_before,used_after=set(),set()
    # Prefer ordinary letter matches; use directional transliterations only
    # for words left unmatched, so an existing English word keeps its match.
    for keys in (old_keys,aliases):
        for block in SequenceMatcher(None,keys,new_keys,autojunk=False).get_matching_blocks():
            for offset in range(block.size):
                i,j=block.a+offset,block.b+offset
                if i in used_before or j in used_after:continue
                used_before.add(i);used_after.add(j)
                source,target=before[i].group(),after[j]
                marks=_accents(source)
                if not marks or all(_accents(target.group()).get(k)==c for k,c in marks.items()):
                    continue  # Missing accents may be added, including via glossary.
                key=keys[i]
                if len(variants[key])>1 and old_counts[key]!=new_counts[key]:return None
                repairs.append((target.start(),target.end(),_casing(source,target.group())))
    for start,end,word in sorted(repairs,reverse=True):cleaned=cleaned[:start]+word+cleaned[end:]
    return cleaned


def _numbers(text):
    # A thousands comma is formatting: 1,000 and 1000 are the same number.
    return [re.sub(r',(?=\d{3}\b)', '', n) for n in re.findall(r'\d+(?:[.,:]\d+)*', text)]


def numbers_kept(raw, cleaned):
    """Every number heard is still in the cleanup, in order (90 must not become 9,000 or 53.5 35.5)."""
    left = iter(_numbers(cleaned))
    return all(any(n == m for m in left) for n in _numbers(raw))


def terms_kept(raw, cleaned, terms):
    """Every glossary term heard is still in the cleanup (Grafana must not become Graf)."""
    raw_cf, cleaned_cf = raw.casefold(), cleaned.casefold()
    has = lambda term, text: term.casefold() in text and re.search(rf'(?<!\w){re.escape(term.casefold())}(?!\w)', text)
    return all(has(term, cleaned_cf) for term in terms if has(term, raw_cf))
