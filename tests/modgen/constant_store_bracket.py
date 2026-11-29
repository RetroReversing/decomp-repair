"""Generators for constant_store_bracket: runs of `global = literal;` with repeated literals, locals holding constants, and breakers."""


def args(rng):
    name = rng.choice(["f"] * 12 + ["A::f"])
    globs = rng.sample(["gA", "gB", "gC", "gD", "gE", "gF", "gG"], rng.randint(3, 6))
    lits = rng.sample(["0xFF", "0x40", "0x10", "1", "2", "0", "3u", "0x7L", "5", "010", "00"], 4)
    if rng.random() < .93:
        lits = [x for x in lits if x not in ("010",)]
    decl = ""
    held = None
    if rng.random() < .25:
        held = rng.choice(["reset", "g"])
        decl = f"    u8 {held} = 0xFF;\n"
    lines = []
    for _ in range(rng.randint(3, 12)):
        r = rng.random()
        if r < .8 or not lines:
            v = rng.choice(lits + lits + ([held] if held else []) + (["gB"] if r > .75 else []))
            lines.append(f"    {rng.choice(globs + globs[:2])} = {v};")
        elif r < .87:
            lines.append(rng.choice(["    g();", "    i = 3;", "    k = gA;", "    p->x = 1;", "    gA++;"]))
        elif r < .93:
            lines.append(f"    {rng.choice(globs)}={rng.choice(lits)} ;")
        else:
            lines.append("    if (n) { gA = 1; gB = 2; }")
    hdr = rng.choice(["", "", "", "#define M 1\n", "volatile int z;\n"])
    src = f"void {name}(int n, struct S *p) {{\n    int i, k;\n{decl}" + "\n".join(lines) + "\n}\n"
    return [src, name if rng.random() < .95 else "g", hdr]


FUNCTIONS = {"constant_store_bracket.variants": args}
