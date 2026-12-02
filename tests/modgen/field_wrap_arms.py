"""Generators for field_wrap_arms (tests/module_diff.py): m2c's temporaries around a wrapped field, in the shapes of the docstring."""
LOADS = ["M2C_FIELD(p, s16 *, 2)", "M2C_FIELD(p, u16 *, 4)", "(*(s16 *)((char *)(p) + 2))", "*(s16 *) q", "M2C_FIELD(p, s8 *, 1)",
         "(*(u16 *)((char *)(p) + 6))", "M2C_FIELD(q, s16 *, -2)"]
NUMS = ["0x4180", "-0x20C0", "0x20C1", "0x8000", "100", "- 5", "16384U", "0x10"]


def axis(rng, n, kind):
    load = rng.choice(LOADS)
    bits = "16" if "16" in load or "u16" in load else "8"
    if rng.random() < .1:
        bits = rng.choice(["8", "16"])
    t, c, v = f"temp{n}", f"copy{n}", f"var{n}"
    low, high, k1, k2 = (rng.choice(NUMS) for _ in range(4))
    op1, op2 = rng.choice("+-"), rng.choice("+-")
    decls = "".join(f"    {ty} {x};\n" for ty, x in [(rng.choice(["s16", "s32", "s8"]), t), (rng.choice(["u16", "u32"]), c), ("s16", v)] if rng.random() < .93)
    cast = rng.choice(["", "(s16) ", "(u16) "])
    if kind == "comma":
        body = (f"    {t} = {load};\n    {c} = (u{bits}) {load};\n    {v} = {c} {op1} {k1};\n"
                f"    if (({t} < {low}) || ({v} = {c} {op2} {k2}, (({t} < {high}) == 0))) {{\n        {load} = {cast}{v};\n    }}\n")
    elif kind == "hoisted":
        body = (f"    {t} = {load};\n    {v} = {c} {op1} {k1};\n    {c} = (u{bits}) {load};\n"
                f"    if (({t} < {low}) || ({v} = {c} {op2} {k2}, (({t} < {high}) == 0))) {{\n        {load} = {v};\n    }}\n")
    elif kind == "guard":
        stage = rng.random() < .3
        a1 = f"(s16) ((s32) {c} {op1} {k1})" if rng.random() < .5 else f"(s16) ({c} {op1} {k1})"
        a2 = f"(s16) ({c} {op2} {k2})"
        s1 = f"{v} = {a1}; {load} = {v};" if stage else f"{load} = {a1};"
        body = (f"    {t} = {load};\n    {c} = (u{bits}) {load};\n    if ({t} < {low}) {{ {s1} return; }}\n"
                f"    if ({t} >= {high}) {{ {load} = {a2}; }}\n")
    else:
        body = f"    {load} = (s16) ((u{bits}) {load} {op1} {k1});\n"
        decls = ""
    return decls, body


def args(rng):
    n = rng.randint(1, 3)
    decls, bodies = "", ""
    for i in range(n):
        d, b = axis(rng, i, rng.choice(["comma", "comma", "hoisted", "guard", "guard", "update"]))
        decls += d
        bodies += b
    if rng.random() < .15:
        bodies += "    if (x) { y = 1; }\n"
    if rng.random() < .12:
        bodies = bodies.replace("temp0", "copy0", 1)
    if rng.random() < .1:
        bodies += f"    z = temp0 + {rng.randint(0,9)};\n"
    ret = rng.choice(["void", "void", "s32"])
    tail = "" if ret == "void" else "    return 0;\n"
    if rng.random() < .15 and ret == "void":
        tail = "    if (y) {\n        z = 2;\n    } else {\n        z = 3;\n    }\n"
    src = f"{ret} func(void *p, void *q) {{\n{decls}{bodies}{tail}}}\n"
    return [src, rng.choice(["func"] * 20 + ["nope"])]


FUNCTIONS = {"field_wrap_arms.variants": args}
