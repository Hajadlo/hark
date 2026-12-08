"""Respell Polish-looking or unaccented Czech names in Czech.

Whisper writes Czech names heard in English speech the way English text spells
Slavic names, which is mostly Polish: Lukáš -> Lukasz, Tomáš -> Tomasz,
Šebek -> Szebek, Kučera -> Kuchera. The owner's names are Czech or English, so
a capitalized word that is a known English or Polish rendering of a common
Czech name becomes that name. A capitalized word with a Polish digraph that is
not in the list gets Czech letters for it (Jaroszak -> Jarošak).
"""
from itertools import product
import re
import unicodedata

FIRST_NAMES = """
Lukáš Tomáš Matěj Jiří Ondřej Václav Zdeněk Štěpán Kryštof Vojtěch Přemysl
František Aleš Dušan Luboš Lubomír Luděk Miloš Oldřich Vít Vítězslav Jaromír
Vladimír Zbyněk Jindřich Břetislav Bořivoj Čeněk Jáchym Matouš Antonín
Bohumír Bohuslav Bronislav Stanislav Jaroslav Miroslav Rostislav Ladislav
Vratislav Radomír Vlastimil Vilém Viktor Řehoř Mikuláš Tadeáš Matyáš Ignác
Leoš Otakar Silvestr Valentýn Vavřinec Pavel Svatopluk Vojta Václav Vašek
Péťa Láďa Vítek Zdenda Kuba Mirek Jarda Standa Franta Tonda Ríša
Kateřina Markéta Lucie Barbora Veronika Zuzana Kristýna Eliška Anežka Žofie
Adéla Klára Šárka Denisa Michaela Jaroslava Ludmila Božena Růžena Iveta
Vendula Štěpánka Magdaléna Jitka Jiřina Silvie Vanda Viktorie Vlasta Zdeňka
Dominika Karolína Pavlína Kamila Jarmila Libuše Milena Miroslava Naděžda Soňa
Taťána Emílie Amálie Rozálie Bára Kája Verča Kačka Bohdana Květa Květoslava
"""

SURNAMES = """
Novák Svoboda Novotný Dvořák Černý Procházka Kučera Veselý Horák Němec Pokorný
Pospíšil Hájek Jelínek Král Růžička Beneš Sedláček Doležal Kolář Navrátil
Čermák Vaněk Blažek Kříž Kovář Kratochvíl Bartoš Vlček Polák Kopecký Šimek
Konečný Malý Štěpánek Kadlec Dostál Šťastný Mareš Moravec Sýkora Tichý Vávra
Matoušek Říha Bláha Šebek Ševčík Bureš Hrubý Málek Hrdlička Kubíček Šindelář
Havlíček Jirásek Čech Šedivý Staněk Pešek Vacek Bednář Hlaváček Krejčí Kubát
Tomášek Ondráček Holeček Jaroš Brož Zelenka Hruška Řezníček Škoda Šmíd
Vondráček Zedník Pánek Paleček Dušek Charvát Chalupa Zajíček Ptáček Hanák
Klíma Kovařík Petráček Petržela Rybář Šulc Vlach Votava Žižka Hloušek Hudeček
Vojáček Kalous Šustr Smetana Kohout Lukáš
"""

# Polish forms that are not letter-for-letter renderings of the Czech name.
POLISH = {
    'wojciech': 'Vojtěch', 'wojtek': 'Vojta', 'andrzej': 'Ondřej', 'jerzy': 'Jiří',
    'przemyslaw': 'Přemysl', 'piotr': 'Petr', 'mateusz': 'Matouš', 'maciej': 'Matěj',
    'grzegorz': 'Řehoř', 'katarzyna': 'Kateřina', 'malgorzata': 'Markéta',
    'agnieszka': 'Anežka', 'zofia': 'Žofie', 'mikolaj': 'Mikuláš', 'franciszek': 'František',
    'krzysztof': 'Kryštof', 'szymon': 'Šimon',
}

# Renderings that are also common English words or names stay as written.
ENGLISH = frozenset("""
czech czechs simon vera natalie valerie zak mach holy sima misha sasha dasha mira
kris cash rich vita ales wit wits mares more cesar rosalie susana sonya wanda peta mala
""".split())

# How English and Polish text spells each Czech letter.
RENDERINGS = {
    'č': ('c', 'ch', 'cz', 'tch'), 'š': ('s', 'sh', 'sz'), 'ž': ('z', 'zh'),
    'ř': ('r', 'rz', 'rs', 'rsh', 'rzh'), 'ě': ('e', 'ie', 'ye'), 'ň': ('n', 'ny'),
    'ť': ('t', 'ty'), 'ď': ('d', 'dy'), 'v': ('v', 'w'), 'z': ('z', 's'), 'c': ('c', 'ts'),
}


def fold(word):
    word = unicodedata.normalize('NFD', word.casefold().replace('ł', 'l'))
    return ''.join(c for c in word if not unicodedata.combining(c))


def feminine(surname):
    if surname.endswith(('ý', 'í')):
        return [surname[:-1] + 'á'] if surname.endswith('ý') else []
    if surname.endswith('a'):
        return [surname[:-1] + 'ová']
    if surname.endswith(('ek', 'ec')):
        return [surname[:-2] + surname[-1] + 'ová', surname + 'ová']
    return [surname + 'ová']


def renderings(name):
    parts = [RENDERINGS.get(c, (fold(c),)) for c in name.casefold()]
    return {''.join(p) for p in product(*parts)}


def build_lexicon():
    names = set(FIRST_NAMES.split()) | set(SURNAMES.split())
    names |= {f for s in SURNAMES.split() for f in feminine(s)}
    keys = {}
    for name in names:
        for key in renderings(name):
            keys.setdefault(key, set()).add(name)
    for key, name in POLISH.items():
        keys.setdefault(key, set()).add(name)
    # A key two names share, or that is English, or that is already the name, is not a respelling.
    return {k: next(iter(v)) for k, v in keys.items()
            if len(v) == 1 and k not in ENGLISH and k != next(iter(v)).casefold()}


LEXICON = build_lexicon()
WORD = re.compile(r'[^\W\d_]+')
POLISH_DIGRAPHS = re.compile(r'sz|cz|(?<=[bcdfgkpt])rz|ł', re.I)


def polish_letters(word):
    """Czech letters for Polish digraphs: Szebek -> Šebek, Krzyżak -> Křyžak."""
    if fold(word) in ENGLISH or not POLISH_DIGRAPHS.search(word):
        return word
    return re.sub(r'(?i)sz|cz|rz|ł|w|ż|ś|ć', lambda m: _czech_letter(m.group()), word)


def skeleton(word):
    """How a name sounds, roughly: Loshner, Losner and Lošner share one skeleton."""
    word = fold(word)
    for a, b in (('sch', 's'), ('tch', 'c'), ('sh', 's'), ('zh', 'z'), ('th', 't'), ('tz', 'c'), ('ts', 'c'),
                 ('cz', 'c'), ('sz', 's'), ('rz', 'r'), ('ch', 'c'), ('ck', 'k'), ('w', 'v'), ('y', 'i'),
                 ('j', 'i'), ('z', 's')):
        word = word.replace(a, b)
    return re.sub(r'(.)\1+', r'\1', word)


def accents(word):
    return sum(1 for c in unicodedata.normalize('NFD', word) if unicodedata.combining(c))


def english_words(path='/usr/share/dict/words'):
    try:
        with open(path, encoding='utf-8', errors='ignore') as file:
            return frozenset(line.strip().casefold() for line in file)
    except OSError:
        return frozenset()


class People:
    """Accented names of the owner's colleagues, from a file with one full name per line."""

    def __init__(self, names=()):
        self.words = {}    # skeleton -> {accented word}
        self.persons = {}  # accented word -> [skeletons of each full name it appears in]
        self.first = set() # folded first names, which mark the next word as a surname
        for name in names:
            parts = WORD.findall(name)
            if len(parts) < 2:
                continue
            self.first.add(fold(parts[0]))
            keys = {skeleton(w) for w in parts}
            for w in parts:
                self.words.setdefault(skeleton(w), set()).add(w)
                self.persons.setdefault(w, []).append(keys)

    def match(self, word, neighbours):
        """The one colleague's spelling that sounds like `word`; a neighbouring surname breaks ties."""
        found = self.words.get(skeleton(word), set())
        if len(found) > 1:
            found = {w for w in found if any(self.same_person(w, n) for n in neighbours)}
        return next(iter(found)) if len(found) == 1 else None

    def same_person(self, name, neighbour):
        return any(skeleton(neighbour) in keys for keys in self.persons.get(name, ()))


_people_cache = {}


def load_people(path):
    """People from `path`, re-read only when the file changes; none if it is missing."""
    try:
        stamp = path.stat().st_mtime_ns
    except OSError:
        return People()
    if _people_cache.get('key') != (path, stamp):
        lines = path.read_text(encoding='utf-8').splitlines()
        _people_cache.update(key=(path, stamp), people=People(l for l in lines if l.strip() and not l.startswith('#')))
    return _people_cache['people']


ENGLISH_WORDS = english_words()
# Common Czech first names already spelled right; they only mark the next word as a surname.
PLAIN_FIRST_NAMES = '''Petr Jan Pavel Jakub Michal David Adam Josef Karel Filip Marek Radek Daniel Roman Milan
Richard Patrik Dominik Robert Kamil Libor Martin Ivan Igor Jaroslav Jindra Ondra Honza Tereza Jana Petra Lenka
Hana Eva Anna Marie Martina Monika Ivana Lucie Simona Nikola Denisa Andrea Barbora Veronika'''
FIRST_NAME_KEYS = {fold(n) for n in FIRST_NAMES.split() + PLAIN_FIRST_NAMES.split()} | set(POLISH)
SURNAME_ENDINGS = ((r'icek$', 'íček'), (r'ky$', 'ký'), (r'ska$', 'ská'), (r'ova$', 'ová'))


def surname_letters(word):
    """Czech spelling for a surname heard the English way: Shelnitzky -> Šelnický."""
    out = re.sub(r'(?i)sch|sh|zh|tz', lambda m: _czech_letter({'sch': 'š', 'sh': 'š', 'zh': 'ž', 'tz': 'c'}[m.group().casefold()], m.group()), word)
    for ending, czech in SURNAME_ENDINGS:
        out = re.sub(ending, czech, out)
    return out


def _czech_letter(letters, like=None):
    table = {'sz': 'š', 'cz': 'č', 'rz': 'ř', 'ł': 'l', 'w': 'v', 'ż': 'ž', 'ś': 'š', 'ć': 'č'}
    czech = table.get(letters.casefold(), letters) if like is None else letters
    return czech.upper() if (like or letters)[0].isupper() else czech


def czech_name_spelling(text, people=People()):
    """Respell names: a colleague's name first, then common Czech names, then Czech letters."""
    tokens = list(WORD.finditer(text))
    words = [t.group() for t in tokens]
    out = list(words)
    for i, word in enumerate(words):
        if not word[0].isupper():
            continue
        english = word.casefold() in ENGLISH_WORDS
        neighbours = [words[j] for j in (i - 1, i + 1) if 0 <= j < len(words)]
        colleague = people.match(word, neighbours)
        if colleague and fold(colleague) == fold(word) and accents(colleague) <= accents(word):
            continue  # Never take accents away: Slack may spell Tomáš as Tomas.
        if colleague and (fold(word) == fold(colleague) or not english
                          or any(people.same_person(colleague, n) for n in neighbours)):
            out[i] = colleague
        elif fold(word) in LEXICON:
            out[i] = LEXICON[fold(word)]
        elif i and not english and (fold(words[i - 1]) in FIRST_NAME_KEYS or fold(words[i - 1]) in people.first):
            out[i] = surname_letters(polish_letters(word))
        else:
            out[i] = polish_letters(word)
        if word.isupper() and len(word) > 1:
            out[i] = out[i].upper()
    pieces, last = [], 0
    for token, new in zip(tokens, out):
        pieces += [text[last:token.start()], new]
        last = token.end()
    return ''.join(pieces) + text[last:]
