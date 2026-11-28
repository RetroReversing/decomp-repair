"""Generators for scaled_offset_local (tests/module_diff.py): `((s8 *)p)[idx(x) * 8 + 0x1FF]` and `*(T *)((char *)p + e * S + K)` sites."""


def site(rng):
    ty = rng.choice(["s8", "u8", "char", "s8", "u8", "s16", "f32"])
    base = rng.choice(["p", "rec", "p->q", "a.b", "p . q"])
    expr = rng.choice(["idx(x)", "i", "s->k", "f(a, b)", "n.m", "g(h(1))", "k"])
    scale = rng.choice(["8", "0x10", "4", "12"])
    off = rng.choice(["0x1FF", "0x20", "5", "0X7"])
    form = rng.choice([0, 1, 2, 3])
    if form == 0:
        return f"((({ty} *){base})[{expr} * {scale} + {off}])" if rng.random() < .0 else f"(({ty} *){base})[{expr} * {scale} + {off}]"
    if form == 1:
        return f"({ty} *){base}[{expr} * {scale} + {off}]"
    if form == 2:
        return f"*({ty} *)((char *){base} + {expr} * {scale} + {off})"
    return f"*({ty} *)((char *){base} + ({expr} * {scale}) + {off})"


def args(rng):
    lines = []
    for _ in range(rng.randint(1, 4)):
        s = site(rng)
        stmt = rng.choice([f"sprintf(buf, fmt, {s});", f"t = {s};", f"t = foo(1) + {s};", f"t = {s} + bar(2);", f"while ({s} > 0)\n        {{\n            h();\n        }}",
                           f"return {s};", f"if (n) x = {s};", f"for (i = 0; {s}; i++) g();", f"else y = {s};", f"p++, t = {s};",
                           f"rec = (s8 *)((char *)q + 4);\n        t = {s};", f"t = {s};\n        u = {s};"])
        lines.append("        " + stmt)
    extra = rng.choice(["", "", "", "    s32 off1;\n", "    volatile int z;\n"])
    macro = "#define A 1\n" if rng.random() < .04 else ""
    src = f"{macro}void f(char *p, u8 kind, s32 n)\n{{\n    s32 t;\n{extra}    if (n != 0)\n    {{\n        t = g(n);\n" + "\n".join(lines) + "\n    }\n}\n"
    return [src, rng.choice(["f"] * 15 + ["nope"])]


FUNCTIONS = {"scaled_offset_local.variants": args}
