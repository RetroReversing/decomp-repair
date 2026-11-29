"""Generators for record_lifetime_repairs.variants: a scalar local copied into a record field (`v = n + 1; r.a = v;`), a halfword-cast local read twice
before the next kill, and a `v = 0; if (c) { v = n; }` zero that can sink into an else; typedef'd and anonymous records, wrong field types,
address-taken records, calls and macros between the copy."""


def src(rng):
    fields = rng.choice([("s32 a;", "s32 b;"), ("s32 a, b;", "int c;"), ("s16 a;", "s32 b;"), ("volatile s32 a;", "s32 b;")])
    anon = rng.random() < .35
    typedef = "" if anon else f"typedef struct {{ {fields[0]} {fields[1]} }} Rec;\n"
    rdecl = f"    struct {{ {fields[0]} {fields[1]} }} r;\n" if anon else "    Rec r;\n"
    if rng.random() < .08:
        rdecl += "    Rec r;\n"
    ty = rng.choice(["s32", "s32", "int", "u32", "s16"])
    decl = f"    {ty} v;\n    s32 w;\n" + rdecl
    body = []
    if rng.random() < .75:  # forwarding
        body.append(f"v = {rng.choice(['n + 1', 'n', '5', 'v2 * 2', 'foo(n)', 'n++', 'v'])};")
        if rng.random() < .3:
            body.append(rng.choice(["w = v + 1;", "use(v);", "w = 3;"]))
        body.append(f"r.{rng.choice(['a', 'a', 'b', 'c', 'z'])} = v;")
        if rng.random() < .3:
            body.append(rng.choice(["use(&r);", "use(r.a);", "r.a = 0;", "foo(r.a);", "w = r.a;"]))
    if rng.random() < .5:  # narrow definition
        cast = rng.choice(["(s16)", "(u16)", "(short)", "(unsigned short)", "(s8)"])
        operand = rng.choice(["n", "(n + 1)", "n + 1", "-3", "0x10", "(n)", "(n + 1) + 2"])
        body.append(f"w = {cast} {operand};")
        for _ in range(rng.randint(1, 3)):
            body.append(rng.choice(["use(w);", "use(w + 1);", "n = w;", "w++;", "w = 4;", "use(&w);", "g(w, w);"]))
    if rng.random() < .5:  # sink zero
        zv = rng.choice(["w", "v", "z0"])
        body.append(f"{zv} = 0;")
        body.append(rng.choice([f"if (n > 1) {{\n        {zv} = n + 2;\n    }}", f"if (n) {{\n        {zv} = {zv} + 1;\n    }}", f"if (n) {{\n        {zv} = 5;\n    }} else {{\n        use(1);\n    }}",
                                f"if (n) {{\n        {zv} = 5;\n        use(1);\n    }}"]))
        body.append(rng.choice(["use(w);", "use(v);", ""]))
    if rng.random() < .1:
        body.insert(rng.randint(0, len(body)), rng.choice(["goto end;", "end:", "while (n--) {\n        use(2);\n    }"]))
    text = typedef + ("#define use(x) bar(x)\n" if rng.random() < .05 else "") + "void f(s32 n, s32 v2) {\n" + decl + "".join(f"    {b}\n" for b in body if b) + "}\n"
    return text


def args(rng):
    return [src(rng), rng.choice(["f"] * 24 + ["nope"]), rng.choice(["", "", "typedef struct { s32 a; s32 b; } Rec;\n", "#define foo bar\n"])]


FUNCTIONS = {"record_lifetime_repairs.variants": args}
