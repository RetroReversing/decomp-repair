"""Generators for loop_invariant_sum_stage: a loop body with `base + i + K` chains as arguments or right-hand sides, with spoilers."""


def chain(rng, base, i):
    k = rng.choice(["1", "0x10", "2U", "4"])
    terms = [base, i, k]
    rng.shuffle(terms)
    return " + ".join(terms)


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    ind = "        "
    stmts = []
    for _ in range(rng.randint(1, 4)):
        c = chain(rng, rng.choice(["base", "base", "n", "j"]), rng.choice(["i", "i", "j"]))
        stmts.append(rng.choice([f"{ind}load({c}, 0);", f"{ind}x = {c};", f"{ind}f(a, {c});", f"{ind}if ({c} > 2) {{ y = 1; }}", f"{ind}x = a[{c}];",
                                 f"{ind}y = ({c});", f"{ind}z == {c};", f"{ind}else x = {c};", f"{ind}x = ({c}) * 2;", f"{ind}q = f({c}) + 1;", f"{ind}x += {c};"]))
    if rng.random() < .2:
        stmts.append(f"{ind}j++;")
    if rng.random() < .1:
        stmts.append(f"{ind}base = 3;")
    loop = rng.choice(["for (i = 0; i < n; i++)", "while (i < n)", "for (i = 0; i < n; i++, j++)", "if (c)"])
    body = "\n".join(stmts)
    decl = "".join(rng.choice([f"    {t} {v};\n", ""]) for t, v in [("s32", "i"), ("int", "j"), ("u8", "x"), ("s32", "y")])
    if rng.random() < .3:
        decl += "    u32 base_sum;\n"
    sig = rng.choice(["s32 base, s32 n", "int base, int n, int c", "u16 base, s32 n"])
    src = f"void {name}({sig}) {{\n{decl}    {loop} {{\n{body}\n    }}\n}}\n"
    if rng.random() < .1:
        src = src.replace(" {\n", "\n", 1) if rng.random() < .5 else src
    return [src, name if rng.random() < .95 else "h"]


FUNCTIONS = {"loop_invariant_sum_stage.variants": args}
