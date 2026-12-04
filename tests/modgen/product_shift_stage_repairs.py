"""Generators for product_shift_stage_repairs (tests/module_diff.py): `d = a - (b * (t >> 8));` and `x = (y & 0xFF) * 3;` statements."""
from . import wave90a_shapes as w

SHIFTS = ["d = a - (b * (t >> 8));", "d = (t >> 8) * b;", "d = b * (t >> 4) + c;", "d = (t >> 8) + c;", "d = (t >> 8) - 1;", "d = f((t >> 8) * 2);",
          "d = (t >> 8) * (u >> 3);", "d = a * (acc >> 7);", "d = (acc >> 7) *b;", "*q = (t >> 8) * 2;", "d = ((t >> 8) * 2);", "d = x * ( t >> 8 );"]
MASKED = ["m = (src & 0xFF) * 3;", "m = (src & 0x7F) * 2;", "m = (src & 0xFFFFFFFF) * 4;", "m = (src & 0x1) * 1;", "m = (src & 0xFF) * 0;",
          "n = (src & 0xF) * 16;", "m = (src & 0x1FF) * 5;", "m = (src | 0xFF) * 3;"]
WRITES = ["acc = 3;", "acc += 1;", "acc = acc * 2;", "t = 0;", "t = t + 1;", "x = 1;", "y = acc;", "acc == 1;", "if (a)", "{", "}", "{ acc = 1; }"]


def args(rng):
    name = w.pick_name(rng)
    stmts = []
    for _ in range(rng.choice((1, 2, 3, 4))):
        k = rng.random()
        if k < .55:
            stmts.append(rng.choice(SHIFTS))
        elif k < .8:
            stmts.append(rng.choice(MASKED))
        else:
            stmts.append(rng.choice(WRITES))
        for _ in range(rng.choice((0, 0, 1, 2))):
            stmts.insert(rng.randint(0, len(stmts)), rng.choice(WRITES))
    decls = ["s32 acc;", "s32 t;", "s32 d;", "s32 x;", "s32 y;"]
    mdecl = rng.choice(["u32 m;", "unsigned int m;", "unsigned m;", "s32 m;", "u32 m, n;", "u32 *m;", "u32 m;"])
    decls.append(mdecl)
    if rng.random() < .8:
        decls.append(rng.choice(["u32 n;", "unsigned n;", "s32 n;"]))
    decls = [d for d in decls if rng.random() < .93]
    if rng.random() < .1:
        stmts.append("p = &m;")
    if rng.random() < .05:
        stmts.append("shift_stage = 1;")
    if rng.random() < .05:
        stmts.insert(0, "return m;")
    if rng.random() < .05:
        stmts.insert(0, "#define Z 1")
    src = w.func(rng, name, decls, stmts)
    if rng.random() < .05:
        src = src.replace("= (t >> 8)", "= /* c */ (t >> 8)", 1)
    return [src, w.target(rng, name)]


FUNCTIONS = {"product_shift_stage_repairs.variants": args}
