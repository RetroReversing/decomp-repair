"""Generators for dividend_local_stage.variants: `L = K - (E) / 2;` statements (power-of-two divisors, calls and casts that must not count),
with and without top-of-function integer locals that are dead or live at the statement, inside branches and loops."""

DIVS = ["2", "4", "8", "0x10", "2u", "3", "1", "0x20U", "010", "16"]
EXPRS = ["a * 127 >> 15", "x + 0x80", "(a * b) + 1", "n", "a", "f(x) + 1", "a - b", "x & 0xFF"]


def src(rng):
    locals_ = rng.sample(["t", "u", "cnt", "v"], rng.randint(0, 3))
    decl = "".join(f"    {rng.choice(['s32', 'int', 's16', 'u32', 'signed int'])} {l};\n" for l in locals_)
    if rng.random() < .15:
        decl += "    s32 arr[4];\n"
    stmts = []
    for _ in range(rng.randint(1, 4)):
        e = rng.choice(EXPRS)
        d = rng.choice(DIVS)
        lv = rng.choice(["out", "p->x", "res"] + locals_)
        form = rng.choice([
            f"{lv} = 0xFF - (({e}) + 0x80) / {d};",
            f"{lv} = ({e}) / {d};",
            f"{lv} = K - ({e}) / {d};",
            f"{lv} = g({e}) / {d};",
            f"{lv} = (s32) ({e}) / {d};",
            f"{lv} = ({e}) / {d} + h(1);",
            f"{lv} = ({e}) / {d}, z++;",
            f"{lv} = (({e})) / {d};",
            f"{lv} = a / {d};",
        ])
        stmts.append(form)
        r = rng.random()
        if r < .2 and locals_:
            stmts.append(f"{rng.choice(locals_)} = n;")
        elif r < .35 and locals_:
            stmts.append(f"use({rng.choice(locals_)});")
    body = ""
    for s in stmts:
        r = rng.random()
        if r < .25:
            body += f"    if (n > 1) {{\n        {s}\n    }}\n"
        elif r < .35:
            body += f"    while (n--) {{\n        {s}\n    }}\n"
        else:
            body += f"    {s}\n"
    if rng.random() < .1:
        body += "    goto end;\nend:\n"
    ret = rng.choice(["", "    return out;\n"])
    text = f"s32 f(s32 a, s32 b, s32 x, s32 n) {{\n    s32 out;\n    s32 res;\n{decl}{body}{ret}}}\n"
    if rng.random() < .05:
        text = text.replace("    s32 res;", "    volatile s32 res;")
    return text


def args(rng):
    return [src(rng), rng.choice(["f"] * 24 + ["nope"])]


FUNCTIONS = {"dividend_local_stage.variants": args}
