"""Generators for call_result_one_local: m2c's `temp_v0 = make(); ... temp_v0_2 = make();` with declared locals of equal and different types."""
NAME = "func_80001234"
TYPES = ["struct Rec *", "struct Rec *", "Rec*", "s32", "const struct Rec *", "unsigned int", "void *"]


def variants(rng):
    names = ["temp_v0", "temp_v0_2", "temp_v1", "rec"]
    ty = rng.choice(TYPES)
    decls = []
    for n in names:
        if rng.random() < .8:
            t = ty if rng.random() < .85 else rng.choice(TYPES)
            decls.append(f"    {rng.choice(['', 'register '])}{t}{rng.choice([' ', ''])}{n};\n")
    lines = []
    for _ in range(rng.randint(2, 6)):
        n = rng.choice(names)
        f = rng.choice(["make", "make", "other"])
        kind = rng.random()
        if kind < .5:
            lines.append(f"    {n} = {f}({rng.choice(['', '1', 'a, b'])});\n")
        elif kind < .6:
            lines.append(f"    {n} = (struct Rec *) {f}(1);\n")
        elif kind < .8:
            lines.append(f"    if ({rng.choice(names)} != NULL) {{\n        {rng.choice(names)}->a = 1;\n    }}\n")
        elif kind < .85:
            lines.append(f"    foo(&{n});\n")
        elif kind < .9:
            lines.append(f"    *(s32 *) {n} = 3;\n")
        else:
            lines.append(f"    use({n}, {rng.choice(names)});\n")
    head = rng.choice(["void %s(void) {", "s32 %s(void)\n{"]) % NAME
    return [head + "\n" + "".join(decls) + "".join(lines) + "}\n", NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"call_result_one_local.variants": variants}
