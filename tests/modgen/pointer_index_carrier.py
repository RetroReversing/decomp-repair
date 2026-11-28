"""Generators for pointer_index_carrier (tests/module_diff.py): `p = (i * K) + TABLE;` and its two other spellings on a pointer local."""
from . import common

TYPES = ["Rec", "struct Rec", "const Rec", "void", "u8", "const struct Foo", "Node  ", "unsigned char"]


def rhs(rng, p):
    i = rng.choice(["i", "idx", "arg1", p])
    b = rng.choice(["TABLE", "D_80001000", "base", p])
    k = rng.choice(["0x24", "36", "8", "0x1F", "3"])
    form = rng.randint(0, 5)
    sp = rng.choice(["", " ", "  "])
    if form == 0:
        return f"({i}{sp}*{sp}{k}){sp}+{sp}{b}"
    if form == 1:
        return f"{i} * {k} + {b}"
    if form == 2:
        return f"{b}{sp}+{sp}({i} * {k})"
    if form == 3:
        return f"&{b}[{i} * {k}]"
    if form == 4:
        return rng.choice([f"{b} + {i} * {k}", f"{i} + {k}", f"({i} * {k}) + {b} + 1", f"{b}[{i}]", f"&{b}[{i}]", f"(({i} * {k})) + {b}"])
    return f"{b} + {i} * {k}"


def variants(rng):
    ptrs = [("p", rng.choice(TYPES)), ("q", rng.choice(TYPES))]
    lines = []
    for p, t in ptrs:
        if rng.random() < .9:
            lines.append(f"{rng.choice(['    ', '', '\t'])}{t} *{p};" if rng.random() < .8 else f"    {t}* {p} ;")
    lines.append("    s32 i;")
    for _ in range(rng.randint(1, 7)):
        p = rng.choice(["p", "q", "p", "z"])
        lines.append(f"{rng.choice(['    ', '\t', ''])}{p} = {rhs(rng, p)};{rng.choice(['', ' ', ''])}")
        if rng.random() < .2:
            lines.append(rng.choice(["    f(p);", "    if (x) {", "    }", common.c_text(rng, 3)]))
    src = "void fn(void) {\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src = common.c_text(rng, 3) + src
    return [src, rng.choice(["fn"] * 9 + ["zz"])]


FUNCTIONS = {"pointer_index_carrier.variants": variants}
