"""Generators for switch_tail_scope_unwrap (tests/module_diff.py): a do/while(0) wrapper that ends a switch body, with padding blocks and decoys."""


def args(rng):
    cases = "".join(rng.choice(["        case 1: a = 1; break;\n", "        case 2: g(a); break;\n", "        default: break;\n", "        case 3: h(1);\n"])
                    for _ in range(rng.randint(0, 3)))
    pad = rng.choice(["", "        { long long phantom_wide = x; }\n", "        { s64 phantom_a = 0; }\n", "        s32 q;\n", "        { u64 phantom_b = g(1); }\n"])
    inner = cases + rng.choice(["        case 4: continue;\n", "", "        case 5: v = 2; break;\n"] * 2) + pad
    if rng.random() < .15:
        inner = inner.replace("case", "lab", 1)
    wrap = f"    do {{\n{inner}    }} while (0);\n"
    after = rng.choice(["", "", "        x = 1;\n"])
    sw = f"    switch (v) {{\n{rng.choice(['        case 0: f(); break;\n', ''])}{wrap}{after}    }}\n"
    r = rng.random()
    if r < .1:
        sw = wrap
    elif r < .2:
        sw = sw.replace("switch (v)", "if (v)", 1)
    elif r < .3:
        sw = "    if (c) {\n" + sw + "    }\n"
    if rng.random() < .15:
        sw += rng.choice(["    do { h(2); } while (0);\n", "    do { case 9: break; } while (0);\n"])
    src = f"void f(void)\n{{\n    s32 v;\n{sw}}}\n"
    return [src, rng.choice(["f"] * 19 + ["other"])]


FUNCTIONS = {"switch_tail_scope_unwrap.variants": args}
