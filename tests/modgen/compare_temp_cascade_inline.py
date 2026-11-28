"""Generators for compare_temp_cascade_inline (tests/module_diff.py): texture-load chains with comparison temporaries."""


def args(rng):
    ops = ["==", "==", "!=", "<", ">=", "<=", ">"]
    ks = ["0x40", "0x20", "0x80", "64", "-1", "0x10u", "32"]
    temps = rng.sample(["t1", "t2", "t3", "temp"], rng.randint(1, 3))
    vars_ = ["w", "h", "d"]
    decls = "\n".join(f"    s32 {t};" for t in temps if rng.random() < .93)
    lines = []
    for t in temps:
        v = rng.choice(vars_)
        lines.append(f"    {t} = {rng.choice(['', '('])}{v} {rng.choice(ops)} {rng.choice(ks)}{rng.choice(['', ')'])};".replace("(w", "(w") if rng.random() < .8 else f"    {t} = {v} = 1;")
    conds = []
    for _ in range(rng.randint(2, 7)):
        a, b = rng.choice(vars_), rng.choice(vars_)
        ta = f"({a} {rng.choice(ops)} {rng.choice(ks)})"
        tb = f"({b} {rng.choice(ops)} {rng.choice(ks)})"
        rest = rng.choice([f"{rng.choice(temps)} && {tb}", f"{ta} && {tb}", f"{ta} & {tb}", f"{rng.choice(temps)} & {rng.choice(temps)}", f"{tb} && {ta}", f"{ta} && {tb}", f"{ta}&&{tb}", f"{ta} && {rng.choice(temps)}"])
        conds.append(f"    if ({rest}) {{\n        g({rng.randint(0, 9)});\n    }}" if rng.random() < .9 else f"    if ({rest}) {{ {rng.choice(temps)} = 0; }}")
    mid = rng.choice(["", "", "    w = 1;\n", "    h++;\n", "    p = &w;\n", "    {\n        %s = 2;\n    }\n" % temps[0], "    while (w) { w--; }\n"])
    if rng.random() < .3:
        lines, conds = lines[:1] + conds[:2] + lines[1:], conds[2:]
    body = decls + "\n" + "\n".join(lines) + "\n" + mid + "\n".join(conds) + "\n"
    return [f"void f(s32 w, s32 h, s32 d)\n{{\n{body}}}\n", rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"compare_temp_cascade_inline.variants": args}
