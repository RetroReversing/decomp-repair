"""Generators for compose (tests/module_diff.py): bases and children built by token edits, so merges succeed and collide."""
import re
from . import common

TOKEN = re.compile(r"[A-Za-z_]\w*|0[xX][0-9a-fA-F]+|\d+|\s+|.", re.S)
FAMILIES = ["fa", "fb", "fc", "fd", "fe"]
WORDS = ["x", "y", "0x10", "42", "int", "+", "*", ";", "(", ")", " ", "\n", "foo", "bar_baz", "{", "}", "é", "1"]


def base_text(rng):
    return "".join(rng.choice(WORDS) if rng.random() < .5 else rng.choice(common.C_WORDS) + rng.choice([" ", "", "\n"])
                   for _ in range(rng.randint(0, 30)))


def child_of(rng, base):
    toks = TOKEN.findall(base)
    for _ in range(rng.randint(0, 3)):
        r = rng.random()
        if not toks:
            toks.append(rng.choice(WORDS))
        i = rng.randrange(len(toks))
        if r < .4:
            toks[i] = rng.choice(WORDS)
        elif r < .7:
            toks.insert(i, rng.choice(WORDS))
        else:
            del toks[i]
    return "".join(toks)


def edits(rng):
    base = base_text(rng)
    return [base, child_of(rng, base) if rng.random() < .9 else base_text(rng)]


def merge(rng):
    base = base_text(rng)
    return [base, [child_of(rng, base) for _ in range(rng.randint(0, 3))] if rng.random() < .97 else [base]]


def items(rng, base, with_score=True):
    out = []
    for _ in range(rng.randint(0, 9)):
        rows = rng.choice([None, 0, 1, 2, 3, 5, 5, 8])
        score = rng.choice([None, 10, 20, 30, 30, 5, 0, -3]) if with_score else 1
        out.append([rows, score, rng.choice(FAMILIES), child_of(rng, base)])
    return out


def rank(rng):
    return [items(rng, base_text(rng)), rng.choice([8, 8, 1, 2, 3, 0, 20]), rng.choice([2, 2, 1, 3, 0])]


def compositions(rng):
    base = base_text(rng)
    kids = items(rng, base, False)
    if rng.random() < .3:
        kids = [k[2:] for k in kids]
    return [base, kids, rng.choice([120, 120, 1, 2, 3, 0]), rng.random() < .8]


FUNCTIONS = {"compose.edits": edits, "compose.merge": merge, "compose.rank": rank, "compose.compositions": compositions}
