"""Generators for loop_counter_value_split (tests/module_diff.py): a counter loop, the counter reused for a fresh value, a run, then a guard."""


def args(rng):
    v = rng.choice(["i", "i", "idx"])
    decl = rng.choice([f"    s32 {v};\n    s32 j;\n", f"    s32 j, {v};\n", f"    u8 {v};\n", f"    s32 a, b;\n", f"    s32 {v}, {v}2;\n"])
    loop = rng.choice([f"    for ({v} = 0; {v} < 4; {v}++) {{\n        t[{v} << 2] = 0;\n    }}\n",
                       f"    for ({v} = 0; {v} < n; {v}++)\n        t[{v}] = 0;\n",
                       f"    for ({v} = 0; {v} < 3; {v}++) {{\n        for (j = 0; j < 2; j++) {{ u[j] = {v}; }}\n    }}\n"])
    pre = rng.choice(["", "    h(1);\n", f"    {v} = 3;\n"]) if rng.random() < .3 else ""
    fresh = rng.choice([f"    {v} = g;\n", f"    {v} = g & 7;\n", f"    {v} = {v} + 1;\n", f"    {v} = 0;\n", f"    {v} == 1;\n"])
    run = "".join(rng.choice([f"    {v} &= 0xFF;\n", "    q = 1;\n", f"    w = {v} * 2;\n", "    k(3);\n", "    { x = 1; }\n"]) for _ in range(rng.randint(0, 3)))
    guard = rng.choice([f"    if ({v} != 0) {{\n        for (j = 0; j < {v} * 4; j++) {{ h(j); }}\n    }}\n", "    if (x) { y = 1; }\n",
                        "    while (c) { z(); }\n", ""])
    sink = rng.choice(["", "    res = 0; if (arg0 != NULL)\n    {\n        h(res);\n    }\n"]) if rng.random() < .3 else ""
    body = pre + loop + fresh + run + sink + guard
    if rng.random() < .1:
        body = body.replace("t[", "goto_t[", 1) + "    goto out;\n"
    if rng.random() < .05:
        body = f"    asm(\"nop\");\n" + body
    src = f"void f(s32 *arg0)\n{{\n{decl}{body}}}\n"
    if rng.random() < .07:
        src = src.replace(f"{v}_loop", "x")
    return [src, rng.choice(["f"] * 19 + ["other"])]


FUNCTIONS = {"loop_counter_value_split.variants": args}
