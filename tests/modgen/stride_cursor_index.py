"""Generators for stride_cursor_index (tests/module_diff.py): pointers stepped beside a loop counter over a record table."""
LOOPS = ["for (;;) {", "while (1) {", "do {"]
STEPS = ["            y += 0xF;", "            text += 17;", "            used += 17;", "            ++i;"]


def variants(rng):
    ptypes = rng.choice(["s32", "u8", "void", "const s32", "struct Rec"])
    ext = rng.choice([f"extern {ptypes} gTable;\n" if ptypes != "struct Rec" else "extern struct Rec gTable;\n", "extern s32 gTable;\n", ""])
    alias = rng.random() < .6
    inits = []
    if alias:
        inits += ["    base = &gTable;", "    used = base;", "    text = base + 0x1;"]
    else:
        inits += ["    used = &gTable;", "    text = &gTable + 3;"]
    inits.insert(rng.randint(0, len(inits)), rng.choice(["    i = 0;", "    i = 0U;", "    i = 1;"]) if rng.random() < .95 else "    j = 0;")
    inits.append("    y = 0x3C;")
    steps = list(STEPS)
    if rng.random() < .3:
        steps = [steps[0], steps[3], steps[1], steps[2]]
    if rng.random() < .15:
        steps[3] = "            i += 1;"
    if rng.random() < .1:
        steps[1] = "            text += 0x11;"
    if rng.random() < .1:
        steps.insert(2, "            foo();")
    if rng.random() < .1:
        steps[2] = "            used += 5;"
    loop = rng.choice(LOOPS)
    use = rng.choice(["if (*used != 0) { g(text, y); }", "g(text, *used);", "g(text);", "used = 0;"] if rng.random() < .1 else ["if (*used != 0) {\n                g(text, y);\n            }", "g(text, y, *used);"])
    mid = "\n".join(steps)
    if loop == "do {":
        body = f"    do {{\n            {use}\n{mid}\n    }} while (i < 8U);\n"
    elif loop == "while (1) {":
        body = f"    while (1) {{\n        if (i < 8U) {{\n            {use}\n{mid}\n            continue;\n        }}\n        break;\n    }}\n"
    else:
        body = f"    for (;;) {{\n        if (i < 8U) {{\n            {use}\n{mid}\n            continue;\n        }}\n        break;\n    }}\n"
    decls = "    s32 *base;\n    s32 *used;\n    s32 *text;\n    s32 y;\n    u32 i;\n"
    if ptypes != "s32":
        decls = decls.replace("s32 *", f"{ptypes} *")
    if rng.random() < .1:
        decls = decls.replace("    s32 y;\n", "")
    if not alias:
        decls = decls.replace("    s32 *base;\n", "") if rng.random() < .9 else decls
    if rng.random() < .08:
        decls += "    s32 j;\n"
    src = f"{ext}void f(void)\n{{\n{decls}\n" + "\n".join(inits) + "\n" + body + "}\n"
    return [src, "f" if rng.random() < .96 else "nothere"]


FUNCTIONS = {"stride_cursor_index.variants": variants}
