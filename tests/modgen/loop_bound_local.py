"""Generators for loop_bound_local (tests/module_diff.py): loops testing a counter against a `D_` scalar global, with and without a call or a write
in the body, and `extern` declarations in the source or the header."""
from .wave3_m_common import func

GLOBALS = ["D_8000", "D_80001234", "D_Count", "D_x"]


def loop(rng, g, i):
    op = rng.choice(["<", "<", "<=", "!=", ">", ">="])
    flip = rng.random() < .25
    test = f"{i} {op} {g}" if not flip else f"{g} {rng.choice(['>', '>=', '<', '<='])} {i}"
    inner = rng.choice(["a[i] = 0;", "sum += a[i];", "x++;", f"{g} = 0;", f"{g} += 1;", "bar(i);", "p->n = {};".format(g), "if (i) { y = 1; }", "q = f(i);"])
    body = f"{{\n        {inner}\n    }}"
    k = rng.random()
    if k < .45:
        return f"    for ({i} = 0; {test}; {i}++) {body}"
    if k < .7:
        return f"    {i} = 0;\n    while ({test}) {body}"
    if k < .85:
        return f"    {i} = 0;\n    do {body} while ({test});"
    return rng.choice([f"    for (;{test};) {body}", f"    if (x) for ({i} = 0; {test}; {i}++) {body}", f"    while ({test}) {{\n        {inner}\n    }}"])


def variants(rng):
    g = rng.choice(GLOBALS)
    i = rng.choice(["i", "j"])
    lines = [loop(rng, g, i) for _ in range(rng.choice([1, 1, 2]))]
    if rng.random() < .1:
        lines.insert(0, f"    n_{g[2:].lower()} = 1;")
    if rng.random() < .05:
        lines.insert(0, "    volatile int v;")
    body = "\n".join(lines)
    decls = "    s32 i;\n    s32 j;\n    s32 x;\n" if rng.random() < .85 else ""
    src = func(rng, decls + body)
    ty = rng.choice(["s32", "u8", "f32", "unsigned int", "const u16", "signed char", "u32", "void *", "struct S"])
    decl = f"extern {ty} {g};"
    header = ""
    k = rng.random()
    if k < .45:
        src = decl + "\n" + src
    elif k < .9:
        header = decl
    return [src, "func_80001234" if rng.random() < .97 else "g", header]


FUNCTIONS = {"loop_bound_local.variants": variants}
