"""Generators for block_local_share (tests/module_diff.py): switch arms with block-local declarations of the same name, type and
stars (or not), with uses outside the blocks, address-of, other types and asm."""


def variants(rng):
    var = rng.choice(["_g", "g", "temp"])
    kind = rng.choice(["Gfx *", "Gfx *", "Gfx*", "u8 *", "s32 ", "int ", "unsigned int ", "const Gfx * ", "struct S *", "f32 ", "Gfx **"])
    arms = []
    for n in range(rng.choice([1, 2, 2, 3, 4, 5])):
        k = kind if rng.random() > .12 else rng.choice(["Gfx *", "s32 ", "u8 *"])
        v = var if rng.random() > .1 else var + "2"
        init = rng.choice(["gfx++", "gfx", "cmd[1]", "0"])
        use = rng.choice([f"{v}->w0 = {n};", f"{v} = {n};", f"use({v});", f"h(&{v});", f"x = {v} & 3;", f"x = a && &{v} != 0;"] if rng.random() < .2
                         else [f"{v}->w0 = {n};", f"{v} = {n};", f"use({v});"])
        arms.append(f"        case {n}:\n            {{\n                {k}{v} = {init};\n                {use}\n            }}\n            break;")
    outside = rng.choice([""] * 8 + [f"    {var} = 0;\n", f"    return {var};\n", f"    {var}++;\n"])
    pre = rng.choice([""] * 5 + [f"    s32 {var};\n", "    s32 n;\n", "\n    s32 n;\n"])
    asm = rng.choice([""] * 12 + ['    asm("nop");\n'])
    src = f"Gfx *f(u8 *cmd, Gfx *gfx)\n{{\n{pre}{asm}    switch (*cmd) {{\n" + "\n".join(arms) + f"\n    }}\n{outside}    return gfx;\n}}\n"
    if rng.random() < .05:
        src = src.replace("{\n    switch", "{\n#define Q 1\n    switch")
    if rng.random() < .05:
        src = src.replace("case 1:", "case 1: /* { */")
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"block_local_share.variants": variants}
