"""Generators for base_sum_local.variants: a parenthesised sum `(x4 + step)` in one statement and `(x4 + 64)` in a later nested block, with integer and
pointer locals at the top (dead or live), parameters, loops and gotos, impure addends and equal addends."""

ADD1 = ["step", "8", "n * 2", "step + 1", "0x10", "tab[i]"]
ADD2 = ["64", "step", "n * 2", "0x20", "i", "foo(2)", "q++", "x4"]


def src(rng):
    base = rng.choice(["x4", "p"])
    ptr = base == "p" or rng.random() < .15
    params = ["s32 x4", "s32 step", "s32 n"] if base == "x4" else ["u8 *p", "s32 step", "s32 n"]
    if rng.random() < .3:
        params.append("u32 ch")
    decls = []
    if base == "x4" and ptr:
        decls.append("    u8 *x4_b;\n")
    top = rng.sample(["t", "u", "idx", "m"], rng.randint(0, 3))
    for t in top:
        decls.append(f"    {rng.choice(['s32', 's32', 'int', 'u32', 'long'])} {t};\n")
    if rng.random() < .15:
        decls.append("    u8 *ptr2;\n")
    if rng.random() < .1:
        decls.append("    s32 tab[4];\n")
    a1, a2 = rng.choice(ADD1), rng.choice(ADD2)
    first = rng.choice([f"gfx(a, ({base} + {a1}));", f"v = ({base} + {a1});", f"x = foo(({base} + {a1}), 2);", f"gfx(({base} + {a1}));"])
    inner = rng.choice([f"gfx(b, ({base} + {a2}));", f"h = ({base} + {a2});\n        use(h);", f"if (z) {{\n            g(({base} + {a2}));\n        }}", f"use(({base} + {a2}));"])
    pre = rng.choice(["", "", "    use(1);\n", "    while (n--) {\n        use(2);\n    }\n", "    goto skip;\nskip:\n"])
    mid = rng.choice(["", "", f"    {rng.choice(top)} = 5;\n" if top else "", f"    use({rng.choice(top)});\n" if top else ""])
    block = rng.choice(["if (ch >= 0xC0) {", "if (n) {", "while (n) {"])
    pre_block = rng.choice(["", "", "        t = 1;\n", "        use(3);\n"]) if "t" in top else rng.choice(["", "        use(3);\n"])
    text = (f"void f({', '.join(params)}) {{\n" + "".join(decls) + pre + f"    {first}\n" + mid + f"    {block}\n{pre_block}        {inner}\n    }}\n"
            + rng.choice(["", "    use(x4);\n", ""]) + "}\n")
    if rng.random() < .05:
        text = text.replace("    use(1);\n", "    volatile s32 vv;\n")
    return text


def args(rng):
    return [src(rng), rng.choice(["f"] * 24 + ["nope"])]


FUNCTIONS = {"base_sum_local.variants": args}
