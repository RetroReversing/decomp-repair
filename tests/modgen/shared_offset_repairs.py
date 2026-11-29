"""Generators for shared_offset_repairs: a scalar local multiplied by one constant in 2-8 raw typed stores (`*(s32 *)(base + v * 8) = 1;`)
with rebases between, scale spellings (suffixes, hex, out of range), header macros, nested scopes and refusals."""
HEADERS = ["", "", "", "", "#define K 3\n", "#define LOAD(p) ((p)->v)\n", "#define BAD(p) ((p)->v = 1)\n", "typedef volatile int vint;\n", "#define ROW(x) (x)\n", "#define SIZE 4\n"]


def source(rng):
    ty = rng.choice(["s32", "u32", "int", "unsigned int", "u8"])
    scale = rng.choice(["8", "8", "16", "0x10", "4u", "4U", "12L", "300", "0", "1", "256", "0x100", "4"])
    other = scale if rng.random() < .8 else rng.choice(["8", "4", "16"])
    n = rng.randint(1, 5)
    lines = [f"void f(s32 base, {ty} a) {{", f"    {ty} v;", "    s32 *p;"]
    if rng.random() < .1:
        lines.append(f"    {ty} v;")
    lines.append("    v = a;")
    inner = rng.random() < .15
    if inner:
        lines.append("    {")
    for i in range(n):
        sc = scale if i == 0 else other
        store = rng.choice([f"*(s32 *)(base + v * {sc}) = 0;", f"*(s32 *)(base + v * {sc}) = 0;", f"*(u32 *)(p + v * {sc}) = 1;", f"*(int *)(base + v * {sc}) = 1;",
                            f"*(s32 *)(base + v * {sc}) = 2;", f"*(s32 *)(base + v * {sc} + K) = 0;"])
        lines.append("    " + store)
        if rng.random() < .35:
            lines.append("    " + rng.choice(["p = base;", "p = p + 4;", "base = base + 8;", "p = LOAD(base);", "p = BAD(base);", "p = ROW(base);", "foo();", "p = foo(base);",
                                              "if (a) { v = 1; }", "v++;"]))
    if inner:
        lines.append("    }")
    if rng.random() < .1:
        lines.append("    use(&v);")
    if rng.random() < .08:
        lines.append("    use(v);")
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 20 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"shared_offset_repairs.variants": args}
