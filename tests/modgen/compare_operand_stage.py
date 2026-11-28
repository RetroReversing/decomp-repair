"""Generators for compare_operand_stage (tests/module_diff.py): `if (d1 < (a - b))` on float locals, with identity helpers."""
NAME = "run"
OPS = ["a - b", "sum.y - out.y", "p->x + 1.5f", "c * d", "a - id(b)", "a - nope(b)", "a - b - c", "1.0 - x"]


def variants(rng):
    ty = rng.choice(["f32", "float", "f64", "double"])
    helpers = ""
    if rng.random() < .6:
        h = rng.choice(["inline", "static", "static inline"])
        helpers = f"{h} {rng.choice(['f32', 'float', 'double'])} id({rng.choice(['f32', 'float', 'double'])} v) {{ return v; }}\n"
        if rng.random() < .2:
            helpers = helpers.replace("return v", "return w")
    decls = "".join(f"    {ty} d{n};\n" for n in range(1, 3) if rng.random() < .95)
    lines = []
    for _ in range(rng.randint(0, 4)):
        e = rng.choice(OPS)
        cmp_ = rng.choice(["<", ">", "<=", ">=", "=="])
        left = rng.choice(["d1", "d2", "q"])
        lines.append("    " + rng.choice(["", "", "x = 1; "]) + f"if ({left} {cmp_} ({e})) {{\n        g();\n    }}\n")
    extra = rng.choice(["", "", "", "    volatile int z;\n", "    int __stage_cmp_f32;\n", "    f32 d1;\n"])
    src = helpers + "void " + NAME + "(void)\n{\n" + decls + extra + "".join(lines) + "}\n"
    return [src, NAME if rng.random() < .95 else "other", ""]


def identities(rng):
    return [variants(rng)[0]]


FUNCTIONS = {"compare_operand_stage.variants": variants, "compare_operand_stage.identities": identities}
