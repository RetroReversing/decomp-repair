"""Generators for store_constant_web (tests/module_diff.py): loops storing literals to one field."""
NAME = "run"

FIELDS = ["->cn[3]", "->cn[ 3 ]", ".f", "->x", "->cn[2]"]
VALUES = ["0", "0x80", "0xFF", "1", "0x00", "7", "010", "00", "0Xa0"]


def variants(rng):
    lines = []
    for _ in range(rng.randint(2, 8)):
        base = rng.choice(["v", "v", "w"])
        field = rng.choice(FIELDS[:2]) if rng.random() < .7 else rng.choice(FIELDS)
        value = rng.choice(VALUES[:6]) if rng.random() < .97 else rng.choice(VALUES)
        pre = rng.choice(["    ", "    ", "\t", ""])
        lines.append(f"{pre}{base}{field} = {value};")
        if rng.random() < .15:
            lines.append("    i += 1;")
    loop = rng.choice(["for (i = 0; i < n; i++) {", "while (i < n) {", "do {"])
    close = "} while (i < n);" if loop == "do {" else "}"
    decl = rng.choice(["", "    s32 i;\n", "    s32 i;\n    s32 value;\n", "    u8 *q;\n    s32 i;\n"])
    outside = rng.choice(["", "    v->cn[3] = 5;\n    v->cn[3] = 0;\n"])
    asm = "    asm(\"nop\");\n" if rng.random() < .03 else ""
    src = f"void {NAME}(void)\n{{\n{decl}{outside}{asm}    {loop}\n" + "\n".join(lines) + f"\n    {close}\n}}\n"
    return [src, NAME]


FUNCTIONS = {"store_constant_web.variants": variants}
