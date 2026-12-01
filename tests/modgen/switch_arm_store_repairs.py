"""Generators for switch_arm_store_repairs (tests/module_diff.py): a switch whose arms each end `v = X; break;`, followed by `G = v;`
after only the ends of plain blocks."""

EXPRS = ["(const u16 *)((const u8 *)table + 0x1C4)", "a + 1", "b", "reader(mode, 1)", "G + 1", "n++", "x = 3", "sizeof(int)", "m[0] * 2", "(s32) 7"]


def arm(rng, v, labels):
    expr = rng.choice(EXPRS[:3] * 4 + EXPRS[3:])
    pre = rng.choice([""] * 5 + ["            n = 2;\n", "            f();\n"])
    return f"{labels}\n{pre}            {v} = {expr};\n            break;\n"


def args(rng):
    v = rng.choice(["v", "v", "w"])
    n = rng.randint(1, 4)
    arms = ""
    for k in range(n):
        labels = rng.choice([f"        case {k}:", f"        case {k}:\n        case {k + 10}:", f"        default:" if k == n - 1 else f"        case {k}:"])
        a = arm(rng, v if rng.random() < .95 else "u", labels)
        arms += a
    sw = f"        switch (m[0]) {{\n{arms}        }}\n"
    if rng.random() < .05:
        sw = sw.replace("break;", "return;", 1)
    wrap = rng.choice([("    {\n        u8 *m = mode;\n", "    }\n")] * 4 + [("    m = mode;\n", ""), ("    if (n) {\n", "    }\n"), ("    while (n) {\n", "    }\n"), ("    {\n    {\n", "    }\n    }\n")])
    store = rng.choice([f"    G = {v};\n"] * 6 + [f"    {v} = {v};\n", f"    G = H;\n", f"    G = {v}; H = 1;\n", "    H = reader(mode, 8);\n"])
    mid = rng.choice([""] * 6 + ["    k();\n"])
    decls = f"    const u16 *{v};\n    s32 n;\n    u8 *m;\n"
    if rng.random() < .1:
        decls += rng.choice(["    s32 G;\n", "    u16 *G[2];\n", "    s32 H = 1;\n"])
    if rng.random() < .1:
        decls += f"    {v} = 0;\n"
    pre = "extern u8 mode[];\nextern const u16 *volatile G;\nextern s32 H, K;\nextern void table(void);\n"
    src = f"{pre}\nvoid f(void) {{\n{decls}\n    n = reader(mode, 1);\n{wrap[0]}{sw}{wrap[1]}{mid}{store}    H = reader(mode, 8);\n}}\n"
    if rng.random() < .05:
        src = src.replace("n = reader", "asm(\"\"); n = reader")
    if rng.random() < .2:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 40 + ["z"])]


FUNCTIONS = {"switch_arm_store_repairs.variants": args}
