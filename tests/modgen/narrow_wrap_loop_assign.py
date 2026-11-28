"""Generators for narrow_wrap_loop_assign (tests/module_diff.py): an s16/s8 local set from an expression then wrapped by a while loop or m2c's goto form."""
NAME = "func_80001234"


def args(rng):
    kind = rng.choice(["s16", "s16", "s16", "short", "s8", "signed char", "u16", "s32"])
    v = rng.choice(["angle", "a", "t"])
    decl = rng.choice([f"    {kind} {v};\n", f"    {kind} {v};\n", f"    {kind}  {v} ;\n", ""] if rng.random() < .95 else [""])
    value = rng.choice(["offset + (direction(dx, dy) + 0xC00)", "x", "f(a, b) - 3", " y * 2 "])
    pre = rng.choice([f"    {v} = {value};\n"] * 6 + [f"    if (c) {v} = {value};\n", f"    {v} == {value};\n", "    g();\n    " + f"{v} = {value};\n"])
    op = rng.choice(["<", "<", "<=", ">", ">="])
    bound = rng.choice(["0", "-1", "- 5", "0x100", "10"])
    sign = rng.choice(["+", "-"])
    stp = rng.choice(["0x1000", "256", "0x10U", "4"])
    form = rng.choice([
        f"    while ({v} {op} {bound}) {{\n        {v} {sign}= {stp};\n    }}\n",
        f"    while ({v} {op} {bound}) {{\n        {v} = {v} {sign} {stp};\n    }}\n",
        f"    while ({v} {op} {bound}) {v} {sign}= {stp};\n",
        f"    while ( {v}<{bound} ) {{ {v} = {v} + {stp}; }}\n",
        f"lbl:\n    if ({v} {op} {bound}) {{\n        {v} {sign}= {stp};\n        goto lbl;\n    }}\n",
        f"lbl: if ({v} {op} {bound}) {{ {v} = {v} {sign} {stp}; goto lbl; }}\n",
        f"    while ({v} {op} {bound}) {{\n        {v} {sign}= {stp};\n        h();\n    }}\n",
        f"    while (q {op} {bound}) {{\n        q {sign}= {stp};\n    }}\n",
    ])
    if rng.random() < .1:
        form += f"    while ({v} {op} {bound}) {{\n        {v} {sign}= {stp};\n    }}\n"
    if rng.random() < .05:
        form += "    goto lbl;\n"
    if rng.random() < .05:
        decl += f"    s32 wrap_{v};\n"
    return [f"void {NAME}(int dx) {{\n{decl}{pre}{form}    return;\n}}\n", NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"narrow_wrap_loop_assign.variants": args}
