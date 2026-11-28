"""Generators for negated_narrow_cast (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "spawn", "f"]


def site(rng):
    t = rng.choice(["s16", "s16", "s8"])
    u = t if rng.random() < .85 else rng.choice(["s8", "s16", "u16"])
    cast = rng.choice([f"({t})", f"( {t} )", f"({t})\n"])
    close = rng.choice([")", "))", ") )"])
    return f"{cast} -M2C_FIELD(p, {u} *, {rng.choice(['0', '4', 'x'])}{close} {rng.choice(['>>', '<<', '>'])} 1"


def function(rng, name):
    body = []
    for _ in range(rng.randint(0, 4)):
        body.append(rng.choice(["x = {s};", "y = a + {s};", "f({s});", "{c}", "/* {s} */", '"{s}";']).format(s=site(rng), c=common.c_text(rng, 3)))
    return "void %s(void) {\n  %s\n}\n" % (name, "\n  ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 3))]
    if rng.random() < .1:
        parts = [common.c_text(rng, 6)]
    if rng.random() < .85 and name not in "".join(parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"negated_narrow_cast.variants": variants}
