"""Generators for cursor_read_after_store (tests/module_diff.py)."""
NAME = "func_80001234"


def variants(rng):
    n = rng.randint(1, 3)
    lines = ["    Gfx *p;", "    u32 w;"]
    g = rng.choice(["gCursor", "D_80002000"])
    for _ in range(n):
        cast = rng.choice(["", "(Gfx *) ", "(u8 *)"])
        lines.append("    p = %s%s;" % (cast, g))
        if rng.random() < .7:
            lines.append("    %s = p + %d;" % (g, rng.choice([8, 16])))
        store = rng.choice(["*(u32 *) (q + 4) = w;", "((u32 *) q)->w = x;", "*(u32 *) (p + 4) = w;", "*(u32 *) (q + 4) = f(w);",
                            "x = 1;", "((u32 *) %s)->w = x;" % g, "*(s32 *) q == 3;"])
        lines.append("    " + store)
        if rng.random() < .4:
            lines.append("    r = update(v);")
    pre = rng.choice(["extern Gfx *%s;\n" % g, "extern Gfx *%s;\n" % g, "Gfx *%s;\n" % g, "extern s32 *%s, y;\n" % g])
    src = "%svoid %s(u8 *q) {\n%s\n}\n" % (pre, NAME, "\n".join(lines))
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"cursor_read_after_store.variants": variants}
