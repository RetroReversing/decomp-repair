"""Generators for argument_above_store (tests/module_diff.py): a call argument computed from a global after stores."""

HEAD = """typedef struct { s32 id; char text[0x40]; } Line;
extern s32 gLine;
extern u8 gColumn;
extern Line sLines[];
extern Rec gColor;
extern s32 gOther;
extern u16 gArr[];
void draw(char *, s32, s32, Rec *);
"""

ARGS = ["gLine * 15 + 0x3C", "gLine * 15 + 0x3C", "line * 15 + 0x3C", "gLine + gColumn", "gOther << 2", "gLine", "gLine * k", "gLine->x + 1", "f(gLine) + 1",
        "(gLine & 0xF) | 2", "gArr[gLine] + 1", "a + 1", "1 + 2", "gLine++ + 1", "gLine - 1"]
STORES = ["sLines[gLine].text[gColumn + 1] = 0;", "sLines[line].text[gColumn + 1] = 0;", "gLine = 0;", "*p = 0;", "gOther = 3;", "gArr[k] = gColumn;",
          "gColumn = 1;", "tick();", "gOther = gLine + 1;", "gOther = f(1);", "sLines[gLine].id = 2;"]


def args(rng):
    arg = rng.choice(ARGS)
    third = rng.choice(["{a}", "{a}", "line", "gLine * 15 + 0x3C"]).replace("{a}", arg)
    call = rng.choice([f"draw(sLines[gLine].text, 0x5F, {third}, &color);", f"x = draw(sLines[gLine].text, {third}, 1, &color);", f"if (1) draw(0, 1, {third}, 0);",
                       f"draw(a, {arg}, {third}, c);", f"draw(0, 0, {third}, 0) + 1;"])
    stores = [rng.choice(STORES) for _ in range(rng.choice([1, 1, 2, 3]))]
    gap = rng.choice(["\n", "\n", "\n\n", "\n    // c\n"])
    decls = ["    Rec color = gColor;", rng.choice(["    s32 line = gLine;", "    s32 line = gLine + 0;", "    s32 line;", "    int line = gOther;", "    s32 *line = 0;"]),
             rng.choice(["    s32 k;", "    s32 a, c;", "    u8 b;"])]
    rng.shuffle(decls) if rng.random() < .2 else None
    pre = ""
    if rng.random() < .15:
        pre = "    line = gLine;\n"
    tail = rng.choice(["", "", "    gColumn = line;\n", "    g(line);\n", "    if (1) {\n        line = 2;\n    }\n"])
    mid = ""
    if rng.random() < .2:
        mid = rng.choice(["    tick();\n", "    {\n", "    gOther = 1;\n"])
    body = "\n".join("    " + s for s in stores) + gap.replace("\n\n", "\n\n") + mid + "    " + call + "\n"
    if rng.random() < .15:
        body = body.replace("    " + stores[0], "  " + stores[0], 1)
    src = HEAD + "\nvoid show(void) {\n" + "\n".join(decls) + "\n" + pre + "\n" + body + tail + "}\n"
    header = "" if rng.random() < .8 else "extern s32 gLine2;\nextern u32 gOther;\n"
    return [src, rng.choice(["show"] * 25 + ["nope"]), header]


FUNCTIONS = {"argument_above_store.variants": args}
