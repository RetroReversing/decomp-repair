"""Generators for counted_search_break_for: m2c's counted search (label, `if` found arm, `else` step and goto back)."""


def args(rng):
    ind = "    "
    typ = rng.choice(["s32", "s32", "u8", "s16", "int", "f64", "u64", "u32"])
    wide = {"s32": 4, "u8": 1, "s16": 2, "int": 4, "f64": 8, "u64": 8, "u32": 4}[typ]
    stars = rng.choice(["*", "*", "*", "**", ""])
    cast = rng.choice([typ, typ, "s32", "u8", "s16"])
    step = rng.choice([wide, wide, wide, 4, 1, 8])
    bound = rng.choice(["4", "4U", "8", "0x10", "3", "0", "010" if rng.random() < .1 else "5"])
    cmp = rng.choice(["<", "<", "!="])
    base = rng.choice(["&table", "&table[2]", "table", "other"])
    zero = rng.choice(["0", "0", "0", "1", "0U"])
    test = rng.choice([f"*({cast} *) p == 1", f"*({cast} *) p == 1", "*p == 1", "p->x == 1", "i == 3", f"*({cast}*) p != 0"])
    found = rng.choice(["found = 1;\n        who = i;", "found = 1;", "ok = i;\n        goto out;", "if (a) { b = 1; }"])
    cstep = rng.choice([f"p += {step};", f"p = p + {step};", "p++;"])
    istep = rng.choice(["i += 1;", "i++;", "i = i + 1;", "i += 2;"])
    brace = rng.random() < .6
    again = f"if (i {cmp} {bound}) {{ goto loop_19; }}" if brace else f"if (i {cmp} {bound}) goto loop_19;"
    steps = [istep, cstep] if rng.random() < .8 else [cstep, istep]
    if rng.random() < .1:
        steps = steps[:1]
    arm = "\n        ".join(steps) + "\n        " + again
    pre = f"    i = {zero};\n    p = {base};\n    other = 0;\n"
    if rng.random() < .1:
        pre += "    p = 0;\n"
    loop = (f"{pre}loop_19:\n    if ({test}) {{\n        {found}\n    }} else {{\n        {arm}\n    }}\n")
    if rng.random() < .2:
        loop += loop.replace("loop_19", "loop_20").replace("i = ", "i = ", 1)
    ptr = f"{typ} {stars}p;" if stars else "int p;"
    decl = f"    s32 i;\n    {ptr}\n    s32 other;\n    s32 found;\n    s32 who;\n"
    pre_decl = f"{typ} table[4];\n" if rng.random() < .8 else ""
    src = f"{pre_decl}void func_80001(int a) {{\n{decl}{loop}}}\n"
    return [src, rng.choice(["func_80001"] * 19 + ["other"])]


FUNCTIONS = {"counted_search_break_for.variants": args}
