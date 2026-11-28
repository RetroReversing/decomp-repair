"""Generators for float_literal_chain (tests/module_diff.py): `zero = 0.0f;` then `p->z = zero; p->y = zero;` in m2c style, with and without a do-while fence."""
from . import common

LITS = ["0.0f", "0.0", "1.5f", "0", "-1", "3f", "0x10", "+2.", "1e5f", "1.e-3", ".5f", "5", "0.f"]
LVS = ["p->z", "p->y", "p->x", "a[1]", "D_80001000", "*q", "x.y", "a == b", "p->w", "if (t)", "r", "(s32) w"]
TYPES = ["f32", "s32", "float", "u8", "unsigned int", "void *", "double", "u16"]


def source(rng):
    local = rng.choice(["zero", "tmp", "temp_f0"])
    lit = rng.choice(LITS)
    ty = rng.choice(TYPES) if rng.random() < .15 else rng.choice(["f32", "float", "s32"])
    n = rng.choice([1, 2, 2, 3, 3, 4])
    fence = rng.random() < .35
    stores = [f"{rng.choice(LVS[:9] if rng.random() < .9 else LVS)} = {local if rng.random() < .93 else 'other'};" for _ in range(n)]
    sep = rng.choice(["\n    ", " ", "\n        ", "\n"])
    pre = rng.choice(["", "    s32 i;\n", "    f32 y;\n    x = 1;\n"])
    prefix = rng.choice(["", "", "    foo();\n", "    x = 1;\n", "    do {\n        a = 1;\n    "[0:0]])
    decl = "" if rng.random() < .1 else f"    {ty} {local};\n"
    mid = rng.choice(["", "", "", f"    use({local});\n"])
    if fence:
        opener = rng.choice(["    do {\n        y = 2;\n", "    do { y = 2;", "    do {\n        y = 2;\n        z = 3;\n", "    do {"])
        body = f"{opener}\n        {local} = {lit};\n    }} while (0);{sep}" + sep.join(stores)
    else:
        body = f"    {local} = {lit};{sep}" + sep.join(stores)
    tail = rng.choice(["", "", f"\n    return {local};", f"\n    {local} = 2;", "\n    return 0;"])
    directive = rng.choice([""] * 12 + ["#define X 1\n"])
    name = "foo"
    return f"{directive}void {name}(void) {{\n{decl}{pre}{prefix}{body}{mid}{tail}\n}}\n"


def variants(rng):
    return [source(rng), "foo" if rng.random() < .96 else "bar"]


FUNCTIONS = {"float_literal_chain.variants": variants}
