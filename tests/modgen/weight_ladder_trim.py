"""Generators for weight_ladder_trim: statements wrapped in chains of `do { S } while (0);`, plus loops for the goto pairs."""


def chain(rng, stmt, indent="    "):
    depth = rng.choice([0, 1, 1, 2, 3])
    sp = rng.choice([" ", "", "  "])
    return indent + f"do {{{sp}" * depth + stmt + f"{sp}}} while (0);" * depth if depth else indent + stmt


def stmts(rng, indent="    "):
    out = []
    for _ in range(rng.randint(1, 4)):
        r = rng.random()
        stmt = rng.choice(["b = *(s16 *)((u8 *)table + a);", "use(a, b);", "more(a);", "a = arg1 * 16;", "x++;", "g();"])
        if r < .15:
            stmt = rng.choice(["if (a) { use(a, b); }", "lab: g();", "break;", "continue;", "a = 1; b = 2;", "return;", "x = a ? b : c;"])
        out.append(chain(rng, stmt, indent))
    return "\n".join(out)


def args(rng):
    parts = [stmts(rng)]
    if rng.random() < .7:
        loop = rng.choice(["while", "do", "for"])
        b = stmts(rng, "        ") + "\n        " + rng.choice(["if (c) { cur = nxt; continue; }", "if (n > 3) { break; }", "p += 2;"]) + "\n        " + rng.choice(["cur = nxt;", "x = y;", ""])
        if loop == "while":
            parts.append(f"    while (n > 0) {{\n{b}\n    }}")
        elif loop == "do":
            parts.append(f"    do {{\n{b}\n    }} while (--n != 0);")
        else:
            parts.append(f"    for (i = 0; i < n; i++) {{\n{b}\n    }}")
    if rng.random() < .3:
        parts.append("    if (b) {\n" + stmts(rng, "        ") + "\n    }")
    parts.append(stmts(rng))
    src = "void walk(Obj *arg0, s32 arg1) {\n    s32 a;\n    s32 b;\n    s32 i, n, x, y, c;\n    s32 *cur, *nxt, *p;\n" + "\n".join(parts) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n#ifdef Q\n#endif\n", 1)
    return [src, "walk" if rng.random() < .97 else "g"]


FUNCTIONS = {"weight_ladder_trim.variants": args}
