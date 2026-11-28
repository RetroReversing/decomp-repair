"""Generators for field_array_base_local (tests/module_diff.py): `*(T *)((char *)p + idx * size + K)` sites."""

TYPES = ["s16", "u16", "short", "s32", "u32", "f32", "int", "u8", "s64"]
SIZE = {"s16": 2, "u16": 2, "short": 2, "s32": 4, "u32": 4, "f32": 4, "int": 4}


def term_set(rng, ty):
    size = SIZE.get(ty, 2)
    sz = size if rng.random() < .92 else rng.choice([1, 3, 8])
    base = rng.choice(["(char *)p", "(char *) p", "(char*)p", "(char *)p->q", "(char *)p . q", "(s32 *)p", "(char *)p++", "(char *)(p)"])
    idx = rng.choice([f"(kind * {sz})", f"kind * {sz}", f"({sz} * kind)", f"(a.b * {sz})", f"({sz} * i)"])
    off = rng.choice(["0x1BC", "0x20", "444", "0X10"])
    terms = [base, idx, off]
    rng.shuffle(terms)
    if rng.random() < .85:
        terms = [base, idx, off] if rng.random() < .5 else terms
    return " + ".join(terms) if rng.random() < .95 else " + ".join(terms[:2])


def site(rng):
    ty = rng.choice(TYPES[:7] * 4 + TYPES)
    sp = rng.choice(["", " "])
    return f"*({ty} *){sp}({term_set(rng, ty)})"


def args(rng):
    lines = []
    for _ in range(rng.randint(1, 4)):
        s = site(rng)
        stmt = rng.choice([f"sprintf(buf, fmt, {s}, t);", f"t = {s};", f"{s} = 0;", f"while ({s} > 0)\n        {{\n            h();\n        }}",
                           f"return {s};", f"if (n) x = {s};", f"for (i = 0; {s}; i++) g();", f"else y = {s};", f"sprintf(buf, fmt, {s}, t);"])
        lines.append("        " + stmt)
    extra = rng.choice(["", "", "", "    field1 = 0;\n", "    volatile int z;\n"])
    macro = "#define A 1\n" if rng.random() < .04 else ""
    src = f"{macro}void f(char *p, u8 kind, s32 n)\n{{\n    s32 t;\n{extra}    if (n != 0)\n    {{\n        t = g(n);\n" + "\n".join(lines) + "\n    }\n}\n"
    return [src, rng.choice(["f"] * 15 + ["nope"])]


FUNCTIONS = {"field_array_base_local.variants": args}
