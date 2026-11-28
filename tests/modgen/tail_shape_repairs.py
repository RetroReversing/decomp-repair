"""Generators for tail_shape_repairs: the four m2c shapes (negated flag return, early base local, hardware register store, used before set)."""


def num(rng):
    return rng.choice(["0", "1", "-1", "0x10", "5u", "7"])


def negated(rng):
    ind = rng.choice(["    ", "\t", ""])
    sp = rng.choice(["!(", "! (", "!  ("])
    var = rng.choice(["v", "flag"])
    extra_use = rng.choice(["", "", f"{ind}use({var});\n"])
    return f"{ind}{var} = {num(rng)};\n{extra_use}{ind}if ({sp}a == b)) {{\n{ind}    return {num(rng)};\n{ind}}}\n{ind}return {var};\n"


def early(rng):
    p = rng.choice(["arg0", "arg1", "q"])
    off = rng.choice(["0x6C", "4", "-8"])
    first = f"    if ({'arg1' if p != 'arg1' else 'arg0'}->x == 0) {{ a(); }}\n"
    pre = rng.choice(["", "    foo();\n"])
    sep = rng.choice(["", " "])
    use = f"    if (M2C_FIELD({sep}M2C_FIELD({p}, void **, {off}), s32 *, 4) == 1) {{ b(); }}\n"
    if rng.random() < .15:
        use = use.replace("if (", "x = (", 1).replace(") == 1)", ") == 1);", 1).replace(" { b(); }", "")
    twice = use if rng.random() < .1 else ""
    asg = f"    {p} = 0;\n" if rng.random() < .1 else ""
    return pre + first + use + twice + asg


def hardware(rng):
    sym = rng.choice(["A4500000", "A4600010", "B0000000", "C0000000", "A4500004"])
    out = []
    for _ in range(rng.randint(1, 3)):
        out.append(rng.choice([f"    D_{sym} = x;", f"    D_{sym} == 3;", f"    y = D_{sym};", f"    D_{sym}= 1;", f"    p->D_{sym} = 2;"]))
    return "\n".join(out) + "\n"


def used(rng):
    lv = rng.choice(["LV", "p->x", "arr[1]", "a  .b"])
    back = lv if rng.random() < .85 else rng.choice(["LV", "other"])
    rhs = rng.choice([f"T + (x - T) * k", f"T + 1", "x", f"T"])
    return f"    {lv} = {rhs};\n    T = {back};\n" + rng.choice(["", "", "    use(T);\n", "    T = 1;\n"])


def args(rng):
    name = rng.choice(["f"] * 12 + ["g"])
    parts = [rng.choice([negated, early, hardware, used, used, negated])(rng) for _ in range(rng.randint(1, 3))]
    decl = rng.choice(["    s32 v;\n", "    int flag;\n    s32 T;\n", "    s32 v, T;\n", "", "    f32 T;\n"])
    ext = rng.choice(["", "extern volatile u32 D_A4500000;\n", "extern s16 D_A4600010;\n"])
    src = f"{ext}void {name}(Obj *arg0, Obj *arg1) {{\n{decl}" + "".join(parts) + "}\n"
    if rng.random() < .1:
        src = src.replace(") {", ") {", 1)
    return [src, name if rng.random() < .95 else "h"]


FUNCTIONS = {"tail_shape_repairs.variants": args}
