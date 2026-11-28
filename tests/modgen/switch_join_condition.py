"""Generators for switch_join_condition (tests/module_diff.py): a switch whose arms assign the same value, a default `L: v = e;`, then `if (v ...)`."""


def args(rng):
    v = rng.choice(["v", "flag", "t"])
    e = rng.choice(["a & 0xFF", "x + y", "p->q", "b | c"] * 6 + ["a & 0x1\\n"])
    label = rng.choice(["L1", "join", None])
    arms = []
    for k in range(rng.randint(1, 4)):
        e2 = e if rng.random() < .93 else "other"
        stmt = rng.choice([f"{v} = {e2};\n", f"{v} = {e2};\n", f"x = 3;\n        {v} = {e2};\n", f"{v} = {e2};\n        a = 0;\n"])
        end = rng.choice(["break;", "break;", f"goto {label};" if label else "break;", ""])
        arms.append(f"    case {k}:\n        {stmt}        {end}\n")
    dflt = (f"{label}: " if label else "") + f"{v} = {e};"
    if rng.random() < .05:
        dflt = f"x = 1;"
    decl = rng.choice([f"    s32 {v};\n"] * 4 + [""])
    cond = rng.choice([f"{v} != 0", f"{v}", f"{v} == 1", "q"])
    extra = rng.choice(["", "", f"    {v} = 0;\n", f"    use({v});\n"])
    name = rng.choice(["f"] * 9 + ["g"])
    pre = rng.choice(["", "", f"    {label}: x = 1;\n" if label and rng.random() < .3 else ""])
    mid = "" if rng.random() < .9 else "    z = 1;\n"
    src = (f"void {name}(s32 a) {{\n{decl}{pre}    switch (a) {{\n" + "".join(arms)
           + f"    default:\n        {dflt}\n    }}\n{mid}    if ({cond}) {{ go(); }}\n{extra}}}\n")
    return [src, name]


FUNCTIONS = {"switch_join_condition.variants": args}
