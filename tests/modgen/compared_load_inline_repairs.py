"""Generators for compared_load_inline_repairs (tests/module_diff.py): a load held in a temporary that comparisons (and clamp stores) read."""

LOADS = ["M2C_FIELD(arg0, f32 *, 8)", "arg0->x", "M2C_FIELD(a, s32 *, 0x10)", "p->q->r", "b[k]", "foo(1)", "M2C_FIELD(f(1), f32 *, 4)", "x"]
OPS = ["<", ">", "<=", ">=", "==", "!="]
OTHERS = ["M2C_FIELD(arg1, f32 *, 4)", "arg1->y", "z", "M2C_FIELD(arg2, f32 *, 4)", "w->v", "0"]


def args(rng):
    plans = []
    for n in range(rng.randint(1, 3)):
        t = rng.choice(["temp_fv1", "t", "v"]) + (f"_{n}" if rng.random() < .8 else "")
        load = rng.choice(LOADS) if rng.random() < .85 else rng.choice(LOADS)
        uses = []
        for _ in range(rng.randint(1, 3)):
            k = rng.random()
            o, other = rng.choice(OPS), rng.choice(OTHERS)
            if k < .45:
                uses.append(f"    if ({other} {o} {t}) {{ x = 1; }}")
            elif k < .8:
                uses.append(f"    if ({t} {o} {other}) {{ x = 2; }}")
            elif k < .9:
                uses.append(f"    if ({t} < a[k]) {{\n        a[k] = {t};\n    }}")
            elif k < .95:
                uses.append(f"    y = {t} + 1;")
            else:
                uses.append(f"    if ({t} << 1 < {other}) {{ }}")
        decl = f"    f32 {t};\n" if rng.random() < .6 else ""
        mid = rng.choice(["", "", "    z = 1;\n", "    a[0] = 3;\n", "    foo();\n"]) if rng.random() < .3 else ""
        plans.append(f"{decl}    {t} = {load};\n{mid}" + "\n".join(uses) + "\n")
    pre = rng.choice(["", "    f32 q;\n"]) if rng.random() < .1 else ""
    src = "void f(void) {\n" + pre + "".join(plans) + "}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"compared_load_inline_repairs.variants": args}
