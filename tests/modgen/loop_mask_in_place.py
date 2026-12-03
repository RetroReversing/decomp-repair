"""Generators for loop_mask_in_place (tests/module_diff.py): `if (v != (key & M))` in a loop with `key` set before it."""


def args(rng):
    key = rng.choice(["key", "temp_a3", "var_t8"])
    mask = rng.choice(["0x1FFE000", "0xFF", "255", "0x3FU"])
    op = rng.choice(["!=", "!=", "=="])
    decl = f"    u32 {key};\n" if rng.random() < .93 else ""
    if rng.random() < .1:
        decl = f"    float {key};\n"
    sets = f"    {key} = *src++;\n"
    if rng.random() < .15:
        sets += f"    {key} = {key} + 1;\n"
    if rng.random() < .1:
        sets += f"    g(&{key});\n"
    setup = rng.choice(["    p = table;\n    size = 0x1000;\n", "    p = table;\n", "", "    size = 0x1000;\n    p = table;\n"])
    head = rng.choice(["for (;;) {", "while (1) {", "do {", "for (i = 0; i < 4; i++) {"])
    cond = f"v {op} ({key} & {mask})"
    if rng.random() < .1:
        cond = f"v {op} ({rng.choice(['other', key])} & {rng.choice(['y', mask])})"
    inner = f"        v = *p;\n        if ({cond}) {{\n            p++;\n        }}\n"
    if rng.random() < .1:
        inner += f"        {key} = 0;\n"
    tail = "    } while (p);\n" if head == "do {" else "    }\n"
    if rng.random() < .08:
        cond_outside = f"    if (v != ({key} & {mask})) {{ v = 1; }}\n"
        tail += cond_outside
    src = f"void f(u32 *src, u32 *table)\n{{\n    u32 v;\n    u32 *p;\n    s32 size;\n    s32 i;\n{decl}{sets}{setup}    {head}\n{inner}{tail}}}\n"
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"loop_mask_in_place.variants": args}
