"""Generators for call_result_argument_reuse (tests/module_diff.py): `temp_v0 = f(temp_a0, 2);` with its locals and the refusals."""
NAME = "run"


def variants(rng):
    ty = rng.choice(["s32", "s32", "u8", "int"])
    decls = [f"    {rng.choice(['register ', '', ''])}{ty} temp_a0;\n", f"    {rng.choice(['', 'register '])}{rng.choice([ty, ty, ty, 'u32'])} temp_v0;\n"]
    if rng.random() < .2:
        decls.append("    s32 other;\n")
    if rng.random() < .5:
        decls.insert(1, "\n")
    r, a = rng.choice([("temp_v0", "temp_a0"), ("temp_v0", "temp_a0"), ("temp_v0", "temp_a0"), ("temp_v0", "temp_a0"), ("temp_a0", "temp_a0")])
    lines = []
    if rng.random() < .93:
        lines.append(rng.choice(["    temp_a0 = table[i];\n"] * 4 + ["    temp_a0 = 3;\n", "    while (1) { temp_a0 = 1; }\n", "    use(temp_a0);\n"]))
    lines.append(f"    {r} = {rng.choice(['f', 'g', 'other'])}({a}{rng.choice([', 2', ')', ', x)'])}{';' if rng.random() < .99 else ' {'}\n")
    for _ in range(rng.randint(0, 3)):
        lines.append("    " + rng.choice(["sw(temp_v0 + 1);", "if (temp_v0 != -1) {\n        sw(temp_v0);\n    }", "temp_v0 = 5;", "temp_v0++;", "sw(temp_v0);", "sw(temp_v0);", "sw(temp_v0);", "x.temp_v0 = 1;", "temp_v0 += 1;",
                                          "use(temp_a0);", "y = temp_v0 == 2;", "lbl: temp_v0 = 0;"]) + "\n")
    if rng.random() < .1:
        lines.insert(0, "    if (x) { temp_v0 = 0; }\n")
    if rng.random() < .05:
        lines.insert(0, "    volatile int v;\n")
    src = "void " + NAME + "(void)\n{\n" + "".join(decls) + "".join(lines) + "}\n"
    return [src, NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"call_result_argument_reuse.variants": variants}
