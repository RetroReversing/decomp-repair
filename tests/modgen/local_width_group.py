"""Generators for local_width_group (tests/module_diff.py): word locals joined by copies, each with narrow casts."""
from . import common

NAMES = ["sel", "cur", "idx", "other", "k", "m"]
TYPES = ["s32", "u32", "int", "unsigned int", "unsigned  int", "s16", "u8"]
CASTS = ["u8", "u8", "s8", "char", "unsigned char", "unsigned  char", "signed char", "u16", "s16", "short", "unsigned short"]


def source(rng):
    names = rng.sample(NAMES, rng.randint(2, 4))
    decls = [f"{rng.choice(TYPES[:5] if rng.random() < .93 else TYPES)} {n};" for n in names]
    lines = decls[:]
    if rng.random() < .05:
        lines.append(f"volatile s32 zz;")
    for n in names:
        if rng.random() < .85:
            for _ in range(rng.randint(1, 2)):
                lines.append(f"use(({rng.choice(CASTS if rng.random() < .3 else CASTS[:3])}){n});")
    for _ in range(rng.randint(1, 4)):
        a, b = rng.choice(names), rng.choice(names)
        lines.append(f"{a} = {b};")
    if rng.random() < .1:
        lines.append(f"p = &{rng.choice(names)};")
    if rng.random() < .05:
        lines.append(f"{names[0]} = {names[1]} == 1;")
    if rng.random() < .05:
        lines.insert(rng.randint(len(names), len(lines)), "#if 1")
    body = "\n  ".join(lines)
    return "void f(s32 start) {\n  " + body + "\n}\n" + (common.c_text(rng, 2) if rng.random() < .05 else "")


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"local_width_group.variants": variants}
