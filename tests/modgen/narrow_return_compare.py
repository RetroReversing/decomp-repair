"""Generators for narrow_return_compare (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "spawn", "f"]
NARROW = ["short", "volatile short", "s16", "s8", "u8", "u16", "char", "unsigned char", "unsigned short", "int", "void", "signed char", "volatile  u8"]
CALLEES = ["randomIntBelow", "g", "h"]
LOCALS = ["signed int", "s32", "s16", "int", "u8", "unsigned int", "char", "register int", "long", "s8"]
NUMS = ["3", "0x5EU", "10", "-2", "0", "0x10", "7L"]


def compare(rng, x):
    k, c = rng.choice(NUMS if rng.random() < .98 else ["08"]), rng.choice(["1", "2", "0x4", "5U"])
    sign = rng.choice("+-")
    op = rng.choice(["<", ">", "<=", ">="])
    return rng.choice([f"if ({k} {op} ({x} {sign} {c})) go();", f"if (({x} {sign} {c}) {op} {k}) go();", f"if (({x}+{c}) {op} {k} && z) go();", f"y = {k} {op} ({x} {sign} {c});"])


def function(rng, name):
    ls = rng.sample(["a", "b", "temp_a0", "x"], 2)
    decls = [f"{rng.choice(LOCALS)} {ls[0]}, {ls[1]};" if rng.random() < .3 else f"{rng.choice(LOCALS)} {ls[0]};" for _ in range(1)]
    body = []
    for _ in range(rng.randint(1, 4)):
        body.append(rng.choice([lambda: compare(rng, rng.choice(ls)), lambda: f"{rng.choice(CALLEES)}({rng.choice(ls)} - 1);", lambda: common.c_text(rng, 4)])())
    return "void %s(void) {\n  %s\n  %s\n}\n" % (name, "\n  ".join(decls), "\n  ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    parts = []
    for c in rng.sample(CALLEES, rng.randint(1, 3)):
        parts.append(f"{rng.choice(NARROW)}{rng.choice([' ', ' *', ' '])}{c}();\n")
    parts += [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    if rng.random() < .5:
        rng.shuffle(parts)
    else:
        parts.sort(key=lambda p: "(void)" in p)
    return ["\n".join(parts), name]


FUNCTIONS = {"narrow_return_compare.variants": variants}
