"""Generators for override_store_split (tests/module_diff.py): m2c constants overwritten under a test, then used once."""
from .common import mutate


def args(rng):
    v = rng.choice(["var_v0", "v", "x"])
    cond = rng.choice(["M2C_FIELD(arg0, s32 *, 0x34) < 0", "arg1 == 0", "a != b", "flag", "!flag", "!(a <= b)", "foo(a)", "x = 1", "a < b && c",
                       "(p) == NULL", "M2C_FIELD(arg0, s32 *, 0x34) >= 0"])
    k1, k2 = rng.choice([("4", "-1"), ("1", "0"), ("0x10", "0x20"), ("7", "9"), ("300", "70000"), ("-1", "255"), ("08", "1"), ("a", "b"), ("1.5f", "2.0f")])
    use = rng.choice([f"M2C_FIELD(arg0, s32 *, 0x68) = {v};", f"return {v};", f"out = {v};", f"foo({v});", f"foo({v}, {v});", f"out = {v} + 1;",
                      f"out += {v};", f"{v}++;", f"foo(1, {v});", f"lbl: out = {v};", "out = 5;"])
    typ = rng.choice(["s32", "s32", "u8", "s16", "u16", "int", "char", "void *", "f32", "unsigned int", "s8", "Foo *"])
    form = rng.randint(0, 3)
    pre = rng.choice(["", "", "out = 1;", "other();"])
    decl_pos = rng.choice([0, 0, 1])
    if form == 0:
        core = f"{v} = {k1};\n    if ({cond}) {{\n        {v} = {k2};\n    }}\n    {use}"
    elif form == 1:
        core = f"if ({cond}) {{\n        side();\n        {v} = {k2};\n    }} else {{\n        {v} = {k1};\n    }}\n    {use}"
    elif form == 2:
        core = f"{typ} {v};\n    {v} = {k1};\n    if ({cond}) {v} = {k2};\n    {use}"
    else:
        core = f"if ({cond}) {v} = {k2}; else {v} = {k1};\n    {use}"
    decl = f"{typ} {v};\n    " if form != 2 and decl_pos == 0 else ""
    src = f"{rng.choice(['void', 'int'])} f(Foo *arg0, s32 arg1) {{\n    {decl}{pre}\n    {core}\n    tail();\n}}\n"
    src = mutate(rng, src, [(v, v + "_"), ("= " + k1, "= " + k1 + " + 1"), ("{\n        side();", "{\n        side(); goto x;"), ("tail();", f"use({v});"),
                            (cond, cond.replace("<", "<="))], rounds=(0, 0, 0, 1))
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"override_store_split.variants": args}
