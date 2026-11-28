"""Generators for loop_returns_joined_result (tests/module_diff.py): `for (;;)` search loops with several braced `return`s (literals and calls), optionally a copy fence, damaged in the ways the module refuses."""

RET_TYPES = ["s32", "s32", "int", "u8", "void", "unsigned int", "static s32", "void *", "f32", "u16"]
EXITS = ["return 0;", "return 1;", "return g(sp10);", "return 0x10;", "return -1;", "return ret;", "return;", "return 2u;", "return arg0;"]


def args(rng):
    rtype = rng.choice(RET_TYPES)
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    loop = rng.choice(["for (;;)", "for (;;)", "while (1)", "do", "for (i = 0; i < 4; i++)"])
    n = rng.randint(1, 4)
    ifs = []
    for k in range(n):
        ex = rng.choice(EXITS)
        pre = rng.choice(["", "D_1 = 1;\n            ", "x = 2;\n            "])
        cond = rng.choice(["sp10 == arg0", "h(sp10)", "arg0", "k"])
        if rng.random() < .1:
            ifs.append(f"        if ({cond})\n            {ex}")
        else:
            ifs.append(f"        if ({cond}) {{\n            {pre}{ex}\n        }}")
    inner = "\n".join(ifs)
    if rng.random() < .3:
        inner = f"        a = sp10;\n        do {{ c = a;\n{inner.replace('sp10', 'c')}\n        }} while (0);"
    if loop == "do":
        loop_text = f"    do {{\n        g(&sp10);\n{inner}\n    }} while (1);"
    else:
        loop_text = f"    {loop} {{\n        g(&sp10);\n{inner}\n    }}"
    decls = "    u8 sp10;\n" + rng.choice(["", "", "    u8 a;\n    s32 c;\n    s32 i;\n", "    s32 ret;\n"])
    sw = rng.choice(["", "", "", "    switch (arg0) { case 1: break; }\n"])
    if rng.random() < .15:
        loop_text = "    g(&sp10);\n    if (arg0) { return 1; }\n    if (sp10) { return 0; }"
    tailret = rng.choice(["", "", "    return 3;\n"])
    src = f"{rng.choice(['', 's32 g();', 'extern s8 D_1;'])}\n{rtype} {name}(s32 arg0) {{\n{decls}{sw}    D_1 = 0;\n{loop_text}\n{tailret}}}\n"
    return [src, name if rng.random() < .95 else "g2"]


FUNCTIONS = {"loop_returns_joined_result.variants": args}
