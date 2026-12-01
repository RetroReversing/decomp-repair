"""Generators for guarded_loop_for (tests/module_diff.py): `b = w->f; i = 0; if (b) { do { S(i++) } while (i < b); }` and the
`i = w->f; b = w->g; if (i < b) { do {...} while (i < b); }` start form, with the field's signedness in a header."""

HEADERS = ["typedef struct { char pad[9]; u8 height; } Row;\ntypedef struct { Row *rows; u8 selected, count; s8 delta; } Window;\n",
           "typedef struct { Row *rows; u8 selected; u16 count; s8 delta; } Window;\n",
           "typedef struct { Row *rows; s8 selected; unsigned count; s16 delta; } Window;\n",
           "typedef struct { Row *rows; unsigned  char selected; s32 count; } Window;\n",
           "", "typedef struct { Row *rows; u8 selected, count; } Window;\n"]
BODIES = ["before += w->rows[i++].height;", "before += w->rows[i++].height + w->rows[i++].height;", "before += w->rows[i].height;", "before += w->rows[i++].height; k++;",
          "if (k) before += i++;", "before = i++;", "before += w->rows[i++].height;", "before += w->rows[i++].height;", "before += w->rows[++i].height;"]


def args(rng):
    h = rng.choice(HEADERS)
    fld = rng.choice(["selected", "count", "count", "delta"])
    fld2 = rng.choice(["selected", "count", "delta"])
    decl = rng.choice(["    s16 i, before = 0, total = 0, old;\n    s32 bound;\n    s32 other;\n"] * 6 + ["    s16 i, before;\n    s32 bound;\n    s32 other;\n    volatile s32 v;\n", "    s16 i, before;\n    s32 bound, other;\n"])
    use = rng.choice(["", "", "", "    use(bound);\n"])
    mid = rng.choice(["    old = w->count;\n", "", "    old = lookup(w);\n", "    old = 3;\n", "    bound = 1;\n"])
    one = lambda b, f: (f"    {b} = w->{f};\n{mid}    i = 0;\n    if ({b}) {{\n        do {{ {rng.choice(BODIES)} }} while (i < {b});\n    }}\n")
    first = one("bound", fld)
    if rng.random() < .2:
        first = first.replace("while (i < bound)", "while (i <= bound)")
    second = one("other", fld2) if rng.random() < .7 else ""
    if rng.random() < .8:
        src = f"void total_rows(Window *w)\n{{\n{decl}\n{first}{use}{second}}}\n"
    else:
        start = (f"    i = w->{fld};\n    bound = w->{fld2};\n    before = 0;\n    if (i < bound) {{\n        do {{ {rng.choice(BODIES)} }} while (i < bound);\n    }}\n    use(before);\n")
        if rng.random() < .2:
            start = start.replace(f"i = w->{fld};", "i = bound;")
        if rng.random() < .1:
            start = start.replace("before = 0;", "before = f(bound);")
        src = f"void total_rows(Window *w)\n{{\n{decl}\n{start}}}\n"
    if rng.random() < .05:
        src = src.replace("goto", "").replace("do {", "do { goto x;", 1)
    if rng.random() < .25:
        src = src.rstrip("\n")
    args = [src, rng.choice(["total_rows"] * 40 + ["z"])]
    if rng.random() < .9:
        args.append(h)
    return args


FUNCTIONS = {"guarded_loop_for.variants": args}
