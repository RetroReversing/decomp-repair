"""Generators for address_alias_spelling (tests/module_diff.py): menu functions passing `&D_xxxxxxxx` to calls, headers declaring the globals, assembly naming renamed symbols."""

SYMS = ["D_800D2858", "D_800D2864", "D_800D2870", "D_80100000", "D_800D2860", "sFmtName", "D_800D2858", "D_800D28A0"]
TYPES = ["s32", "u8", "s16", "const s32", "struct Foo", "unsigned int", "float", "volatile u8", "unsigned  char", "union U", "void"]


def args(rng):
    syms = rng.sample(SYMS, rng.randint(2, 4))
    if rng.random() < .85:
        syms = ["D_800D2858", "D_800D2864"] + syms[2:]
    header = []
    for s in syms:
        if rng.random() < .97:
            t = rng.choice(TYPES[:3] + TYPES) 
            star = rng.choice(["", "", "", "", "", "", "*"])
            arr = rng.choice(["", "", "[]", "[4]"])
            header.append(f"{rng.choice(['extern ', '', 'extern '])}{t} {star}{s}{arr};")
    if rng.random() < .1:
        header.append(rng.choice(["// extern s32 D_800D2864;", "/* extern s32 D_800D2864; */", "typedef s32 D_800D2999;", "return D_800D2864;"]))
    target = rng.choice(syms[1:] if rng.random() < .8 else syms)
    lines = []
    if rng.random() < .6:
        lines.append(f"    p = &{syms[0]};")
    for _ in range(rng.randint(2, 7)):
        s = target if rng.random() < .7 else rng.choice(syms)
        lines.append("    " + rng.choice([
            f"fmt(a, &{s}, look({rng.randint(1, 9)}));", f"fmt(&{s}, a);", f"fmt(b, &{s}, look({rng.randint(1, 9)}));", f"fmt(a, &{s}, look({rng.randint(1, 9)}));", f"fmt(a, &{s}, 1);", f"p = &{s};", f"q = a & {s};", f"x = &{s}[1];", f"x = &{s}.f;",
            f"fmt(a, &{s} + 1, 2);", f"return &{s};", f"fmt((s32 *) &{s}, 1);", f"if (f(&{s})) {{ g(1, &{s}); }}", f"fmt(a, &{s}->x, 1);", f"foo(&{s} , 3);",
            f"s32 *w = &{s};"]))
    body = "\n".join(lines)
    asm = ""
    if rng.random() < .5:
        asm = "glabel menu\n" + "\n".join(f" lui $a1, %hi({s})" for s in rng.sample(SYMS + ["D_80100010", "D_800D2868"], 3))
        if rng.random() < .3:
            asm += "\n lui $a0, %hi(D_800D2858)"
    name = rng.choice(["menu"] * 12 + ["other"])
    return [f"void menu(void *a, void *b)\n{{\n    s32 *p;\n{body}\n}}\n", name, "\n".join(header) + "\n", asm]


FUNCTIONS = {"address_alias_spelling.variants": args}
