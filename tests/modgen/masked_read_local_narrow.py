"""Generators for masked_read_local_narrow (tests/module_diff.py): word locals read through `& 0xFF` / `& 0xFFFF`, and their copies."""

STMTS = [
    "side = roll() >> 13;", "side = roll();", "side = (side + 1) & 3;", "side = roll() & 0xFF;", "side = roll() & 0xFFFF;",
    "if (flags[side & 0xFFFF] == 0) {{ keep(side & 0xFFFF); }}", "use(side & 0xFFFF, tries);", "use(side & 0xFF, tries);",
    "tries = flags[side & 0xFFFF];", "tries = side & 0xFFFF;", "tries = side & 0xFFFF;", "tries = side;", "keep(side);", "keep((side + 1) & 0xFFFF);",
    "x = (side + 2) & 0xFFFF;", "p = &side;", "side++;", "side += 2;", "y = side & 0xFFFFFF;", "y = side & 0377;", "return side & 0xFF;",
    "switch (tries & 0xFFFF) {{ case 1: keep(tries); break; }}", "t = side & 0xFFFF;", "keep(t);", "t = side;", "z = t + 1;", "side = t;",
    "q = (side) & 0xFFFF;", "q = *(u8 *)(base + (side & 0xFFFF));", "r = side & 0xFFFFu;", "a = b == side & 0xFF;",
]
GOOD = ["use(side & 0xFFFF, tries);", "tries = flags[side & 0xFFFF];", "tries = side & 0xFFFF;", "t = side & 0xFFFF;", "keep(t);", "x = (side + 2) & 0xFFFF;",
        "side = (side + 1) & 3;", "if (flags[side & 0xFFFF] == 0) {{ keep(tries); }}", "z = t + 1;", "q = (side) & 0xFFFF;"]
DECLS = ["    u32 side;\n"] * 8 + ["    s32 side;\n", "    register u32 side;\n", "    unsigned int side;\n", "    u16 side;\n", "    u32 *side;\n",
         "    u32 side = 0;\n", "    u32 side[2];\n", "    signed int side;\n", "    long side;\n"]


def args(rng):
    decls = rng.choice(DECLS) + rng.choice(["    s32 tries;\n", "    s32 tries;\n    u32 t;\n", "    u32 tries;\n    s32 t;\n", "    s32 tries;\n    u32 t;\n    u32 u2;\n"])
    if rng.random() < .1:
        decls += "    u32 side;\n"
    n = rng.choice([2, 3, 4, 5, 6])
    first = rng.choice(["side = roll() >> 13;"] * 6 + ["side = roll() & 0xFFFF;", "tries = 0;"])
    body = [first] + [rng.choice(GOOD * 5 + STMTS).format() for _ in range(n)]
    for i, line in enumerate(body):
        if rng.random() < .1:
            body[i] = "if (c) {\n        " + line + "\n    }"
    src = "void spawn(Obj *obj) {\n" + decls + "\n" + "\n".join("    " + b for b in body) + "\n    obj->x = 1;\n}\n"
    return [src, rng.choice(["spawn"] * 20 + ["other"])]


FUNCTIONS = {"masked_read_local_narrow.variants": args}
