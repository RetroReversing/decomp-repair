"""Generators for param_working_value: narrow-parameter digit loops (`w = a; if (a < 0) { w = -a; ...`), the `(s16)` read form, and
`v = 5 - n;` statements."""


def args(rng):
    ty = rng.choice(["s16", "u16", "s8", "unsigned short", "const s16", "s32", "signed char"])
    sig = f"void func_80001({ty} a, s32 b)" if rng.random() < .9 else "void func_80001(void)"
    cast = rng.choice(["", "(s16) ", "(s8)"])
    k = rng.random()
    if k < .35:
        body = f"    w = a;\n    if ({cast}a < 0) {{\n        w = -{cast}a;\n        sign = 1;\n    }}\n    use(w);\n"
        if rng.random() < .15:
            body += "    use(a);\n"
        if rng.random() < .1:
            body = body.replace("w = a;", "a = a;", 1)
    elif k < .7:
        body = (f"    w = {cast}a;\n    if (w < 0) {{\n        pad();\n        r = -w;\n    }} else {{\n        pad();\n        r = w;\n    }}\n"
                f"    use(r);\n")
        if rng.random() < .15:
            body = "    s32 r;\n" + body
        if rng.random() < .15:
            body += "    use(a);\n"
    else:
        body = ""
    for _ in range(rng.randint(0, 3)):
        v = rng.choice(["v", "w", "r", "n"])
        body += f"    {rng.choice(['', '  ', '    '])}{v} = {rng.choice(['5', '0x10', '7'])} - {rng.choice(['n', 'v', 'a', 'b'])};\n"
    decl = "    s32 w;\n" if rng.random() < .8 else ""
    return [sig + " {\n" + decl + body + "}\n", rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"param_working_value.variants": args}
