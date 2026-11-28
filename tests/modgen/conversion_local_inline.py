"""Generators for conversion_local_inline (tests/module_diff.py): an integer local set once from a float local or parameter."""
from . import common

INTS = ["s32", "int", "u8", "unsigned char", "short", "s16", "unsigned  int", "signed short", "register s32", "f32", "u64"]
FLOATS = ["f32", "float", "f64", "double", "s32"]


def variants(rng):
    names = rng.sample(["ix", "iy", "n", "k", "cnt"], rng.randint(1, 3))
    fl = rng.sample(["fx", "fy", "fz", "t"], 3)
    decls, sets, uses = [], [], []
    for a, b in zip(names, fl):
        ty = rng.choice(INTS)
        decls.append(f"    {ty} {a};" if rng.random() < .93 else f"    {ty} {a}, other;")
        cast = rng.choice(["", "", f"({rng.choice(['s32', 'u8', 'unsigned char', 'unsigned  short', 'int', 'float'])}) "])
        sets.append(f"    {a} = {cast}{b if rng.random() < .93 else a};")
        if rng.random() < .1:
            sets.append(f"    {a} = 0;")
        if rng.random() < .1:
            sets.append(f"    {b} = 2.0f;")
        for _ in range(rng.randint(0, 3)):
            uses.append(rng.choice([f"    call({a}, 1);", f"    x = {a} + {a};", f"    p = &{a};", f"    {a}++;", f"    f({a});"]))
    if rng.random() < .15:
        rng.shuffle(sets)
    head = ", ".join(f"{rng.choice(FLOATS)} {b}" for b in fl[:rng.randint(0, 3)])
    local_f = [f"    {rng.choice(FLOATS)} {b};" for b in fl[len(head.split(',')) if head else 0:] if rng.random() < .5]
    body = "\n".join(decls + local_f + sets + uses)
    src = f"void fn({head or 'void'}) {{\n{body}\n}}\n"
    if rng.random() < .1:
        src = common.c_text(rng, 3) + src
    return [src, rng.choice(["fn"] * 9 + ["zz"]), rng.choice(["", "typedef float f32;"])]


FUNCTIONS = {"conversion_local_inline.variants": variants}
