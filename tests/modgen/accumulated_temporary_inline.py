"""Generators for accumulated_temporary_inline (tests/module_diff.py): a local built up by `t = E; t op= K;` and read later."""


def expr(rng, names):
    good = [f"(u32) ({names[0]} & 0xFFFF) >> 6", f"{names[0]} + 3", f"{names[0]} * {names[1]}", "7", f"{names[1]}", f"-{names[0]}", "(s32) a", "a << 2"]
    bad = ["f(a)", "*p", "&a", "a++", f"{names[0]} == 1", "a->b", "a - -1", "a && b", "1 ? a : b", "sizeof(a)"]
    return rng.choice(good * 4 + bad)


def args(rng):
    names = rng.sample(["a", "b", "mode", "n"], 2)
    t = rng.choice(["t", "t", "tmp", "u"])
    kind = rng.choice(["s32", "u32", "int", "s32", "u32"] * 3 + ["u8", "s16", "unsigned char", "unsigned  short", "short int", "float", "u16"])
    steps = [f"    {t} = {expr(rng, names)};"]
    for _ in range(rng.choice([1, 1, 1, 2, 3, 0])):
        k = rng.choice(["0x733", "3", "a", "b", "(a + 1)"] * 4 + ["x", "g(1)"])
        steps.append(f"    {t} {rng.choice(['+=', '+=', '+=', '>>=', '/=', '*=', '|=', '-=', '='])} {k};")
    reads = []
    for _ in range(rng.randint(1, 3)):
        reads.append(rng.choice([f"    x = f(a) * {t};", f"    y = g(a) * {t};", f"    foo({t});", f"    x = {t} + 1;", f"    if ({t} > 3) {{ x = {t}; }}", f"    x = {t}\n        + 1;"] * 3
                                + [f"    {t} = 1;", f"    {t}++;", f"    p = &{t};", f"    lab: x = {t};", f"    x = c ? {t} : 2;", f"    s.{t} = 1;"]))
    other = rng.choice(["", "", "", "    a = 5;\n", "    b++;\n", "    x = 0;\n"])
    mid = rng.choice(["", "", "", "    foo(1);\n", "    {\n"])
    body = "\n".join(steps) + "\n" + other + mid + "\n".join(reads) + "\n" + ("    }\n" if mid.strip() == "{" else "")
    decl = f"    {kind} {t};\n" + rng.choice(["    s32 x;\n    s32 y;\n"] * 4 + ["    s32 x, y;\n", "    s32 x;\n    s32 y;\n    volatile s32 z;\n", "    s32 x;\n    s32 y;\n    int c;\n    s32 *p;\n"])
    if rng.random() < .05:
        decl = decl.replace(f"    {kind} {t};\n", "")
    ret = rng.choice(["", "    return x;\n", f"    return {t};\n"])
    src = f"s32 f(s32 a, s32 b) {{\n{decl}{body}{ret}}}\n"
    return [src, rng.choice(["f"] * 15 + ["nope"])]


FUNCTIONS = {"accumulated_temporary_inline.variants": args}
