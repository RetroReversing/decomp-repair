"""Generators for float_prototype_repairs: `f32 g();` callees called with float, double, integer and loaded arguments."""
import random


def arg(rng, params):
    return rng.choice([*params, *params, "arg1", "arg2", "1.0f", "2.5f", "(f32) i", "(float) i", "*(f32 *)p", "*((f32 *)(p + i))", "*(s32 *)p",
                       "M2C_FIELD(D_80000008, f32 *, 4)", "M2C_FIELD(D_8, s32 *, 4)", "*(f32 *)p > 0.0f", "-1.5f", "3", "p", "&x", "*((float *) (q))"])


def src(rng):
    ptypes = [rng.choice(["s32", "f32", "f32", "float", "s32", "u32", "int", "s32 *", "double"] * 3 + ["double"]) for _ in range(3)]
    params = [f"{t} arg{i}" for i, t in enumerate(ptypes)]
    names = [f"arg{i}" for i in range(3)]
    decls = "f32 g();\n" * (rng.random() < .85) + "".join(rng.choice(["s32 h();\n", "s32 h();\n", "extern f32 k();\n", "unsigned int u();\n", "f32 g(f32);\n"]) for _ in range(rng.randint(0, 2)))
    n = rng.randint(1, 3)
    arity = rng.choice([1, 1, 2, 3])
    callee_pick = rng.choice(["g", "g", "g", "h"])
    calls = []
    for _ in range(n):
        callee = callee_pick if rng.random() < .9 else rng.choice(["h", "k", "u"])
        args = ", ".join(arg(rng, names) for _ in range(arity if rng.random() < .95 else arity + 1))
        calls.append(f"    {rng.choice(['a', 'b'])} = {callee}({args});")
    body = "\n".join(calls)
    tailcall = rng.choice(["", "", f" + g({', '.join(arg(rng, names) for _ in range(arity))})"])
    s = f"{decls}\nf32 {rng.choice(['m', 'm', 'z'])}({', '.join(params)}) {{\n    f32 a;\n    s32 b;\n    f32 x;\n    void *p;\n\n{body}\n    return a{tailcall};\n}}\n"
    if rng.random() < .05:
        s = s.replace("{", "{ #if 1", 1)
    return s


def args(rng):
    return [src(rng), rng.choice(["m"] * 9 + ["other"])]


FUNCTIONS = {"float_prototype_repairs.variants": args}
