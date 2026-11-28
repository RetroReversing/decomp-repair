"""Generators for accumulate_separate_dest (tests/module_diff.py): `acc += f(x);`, `acc = acc + E;`, `acc = E + acc;` after a declaration block,
sometimes followed by a shift-pair return."""

STMTS = ["acc += f(x);", "acc = acc + f(x);", "acc = f(x) + acc;", "acc *= x + 1;", "acc = acc * a + b;", "acc |= b[x];", "acc ^= (x << 2);", "acc += acc;",
         "acc = acc & g(1, (2));", "other += 1;", "acc -= 1;", "acc += x++;", "acc = f(x) | acc;", "acc += y = 2;", "acc = acc + (a + b);"]


def args(rng):
    ty = rng.choice(["s32", "int", "u32", "unsigned int", "s16", "float"])
    decl = f"    {ty} acc;\n    s32 other;\n"
    if rng.random() < .3:
        decl += "    s32 temp_v0;\n"
    if rng.random() < .2:
        decl += "\n    s32 y;\n"
    if rng.random() < .1:
        decl = "    int z, acc;\n" + decl
    mid = rng.choice(["", "    acc = 0;\n"])
    body = "\n".join("    " + rng.choice(STMTS) for _ in range(rng.randint(1, 4)))
    if rng.random() < .3:
        body = f"    while (x) {{\n        {rng.choice(STMTS)}\n    }}\n" + body
    ret = rng.choice(["    return acc;\n", "    return (acc << 16) >> 16;\n", "    return ((s32) (acc << 0x10)) >> 0x10;\n", ""])
    src = f"s32 f(s32 x, s32 a, s32 b) {{\n{decl}{mid}{body}\n{ret}}}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"accumulate_separate_dest.variants": args}
