"""Generators for loop_depth_tie_repairs (tests/module_diff.py): do/while loops and statements reading a parameter."""
from . import common


def stmt(rng, params):
    p = rng.choice(params) if params else "x"
    q = rng.choice(params + ["i", "t"]) if params else "t"
    k = rng.random()
    if k < .3:
        cond = rng.choice(["i < n", "(i < n)", "0", "(0)", "( 0 )", "i--", "f(i) > 0"])
        inner = rng.choice([f"t = {p} + i;", "i++;", "if (c) { break; }", "continue;", f"t += {q};"])
        return f"    do {{\n        {inner}\n        i++;\n    }} while ({cond});"
    if k < .6:
        return f"    t = {p} + {rng.choice(['1.0f', 'i', q])};"
    if k < .75:
        tail = rng.choice([" else { t = 0; }", ""])
        return f"    t = {p} * 2;\n    if (t < c) {{\n        c = t;\n    }}{tail}"
    if k < .8:
        return f"    {p} = {p} + 1;"
    if k < .85:
        return "lab: t = 1;"
    return common.c_text(rng, 4)


def variants(rng):
    params = rng.sample(["a", "arg0", "arg7", "n", "y", "z"], rng.randint(0, 3))
    kinds = [rng.choice(["f32", "s32", "double", "float", "f32 *", "u8"]) for _ in params]
    sig = ", ".join(f"{k} {p}" for k, p in zip(kinds, params)) or rng.choice(["void", ""])
    body = ["    s32 i;", "    f32 t;", "    f32 c;"] + [stmt(rng, params) for _ in range(rng.randint(1, 5))]
    name = "func_80001234" if rng.random() < .95 else "missing"
    other = rng.choice(["", "void other(void) {\n    x = 1;\n}\n"])
    return [other + f"void {name}({sig}) {{\n" + "\n".join(body) + "\n}\n", name]


FUNCTIONS = {"loop_depth_tie_repairs.variants": variants}
