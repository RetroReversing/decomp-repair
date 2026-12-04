"""Generators for collapsed_guard_lifetime_merge (tests/module_diff.py): random integer-lifetime functions (the sibling generator)
with `if (c) { S } else { S }` guards spliced in so the collapse and the merge both fire in a good share of cases."""
from . import common
from .integer_lifetime_repairs import HEADERS, NAME, function, pick

ARMS = ["g();", "x = 1;", "use(v);", "return;", "g(1);\n        h(2);"]


def guard(rng):
    cond = rng.choice(["temp", "a == b", "(s8) x", "f(x)", "x = 1", "!p"])
    a = rng.choice(ARMS)
    b = a if rng.random() < .85 else rng.choice(ARMS)
    return f"    if ({cond}) {{\n        {a}\n    }} else {{\n        {b}\n    }}\n"


SEED = common.test_constants("collapsed_guard_lifetime_merge")["SOURCE"]
EDITS = [("flag", "state"), ("signed_v", "sv"), ("level", "lvl"), ("if (flag & 0xFF)", "if (flag)"), ("flag = 0;", "flag = 1;"),
         ("s16 level;", "s32 level;"), ("s32 signed_v;", "s16 signed_v;"), ("note(word);", "note(word); note(1);"),
         ("if (word != 0)", "if (word > 3)"), ("level = 0;", "level = signed_v;"), ("clamp", "clamq")]


def args(rng):
    if rng.random() < .6:
        src = common.mutate(rng, SEED, EDITS)
        return [src, rng.choice(["clamp"] * 9 + ["zz"]), pick(rng, HEADERS)]
    src = function(rng)
    if rng.random() < .8:
        k = src.find("{\n") + 2
        src = src[:k] + guard(rng) + src[k:]
    if rng.random() < .3:
        src = src.replace("\n}\n", "\n" + guard(rng) + "}\n")
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return [src, NAME if rng.random() < .97 else "g", pick(rng, HEADERS)]


FUNCTIONS = {"collapsed_guard_lifetime_merge.variants": args}
