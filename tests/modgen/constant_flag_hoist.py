"""Generators for constant_flag_hoist: `if (c) v = K; else if (!c) v = K; else v = J;` after an earlier `if`."""
from .wave3_m_common import func

K = ["1", "0", "2", "0x10", "5u"]


def chain(rng, c, v, k):
    j = rng.choice(K)
    form = rng.randrange(4)
    k2 = k if rng.random() < .9 else rng.choice(K)
    c2 = c if rng.random() < .95 else "other"
    if form == 0:
        return f"if ({c}) {v} = {k}; else if (!{c2}) {v} = {k2}; else {v} = {j};"
    if form == 1:
        return f"if ({c}) {{\n        {v} = {k};\n    }} else if (!{c2}) {{\n        {v} = {k2};\n    }} else {{\n        {v} = {j};\n    }}"
    if form == 2:
        return f"if ({c}){{{v} = {k};}}\n    else if (! {c2}) {v} = {k2};\n    else\n        {v} = {j};"
    return f"if ({c})\n        {v} = {k};\n    else if (!{c2})\n        {v} = {k2};\n    else\n        {v} = {j};"


def variants(rng):
    c, v = rng.choice([("c", "flag"), ("arg0", "v"), ("x", "t0")])
    k = rng.choice(K)
    pre = [rng.choice(["if (a) {\n        foo();\n    }", "if (b == 2) bar();"])] if rng.random() < .85 else []
    for _ in range(rng.randint(0, 1)):
        pre.append(rng.choice(["if (a) {\n        foo();\n    }", "if (b == 2) bar();", "x = 1;", "foo(%s);" % rng.choice([v, "1"]), "while (n) { n--; }",
                               "iffy = 1;", "%s = 3;" % v, "{\n        if (q) { z = 1; }\n    }"]))
    c1 = chain(rng, c, v, k)
    inner = "\n        ".join(pre + [c1]) + f"\n        if (!{v}) goto L;"
    if rng.random() < .15:
        inner = inner.replace("goto L;", "goto L;\n        " + chain(rng, c, v, k))
    body = f"    int {v};\n    {rng.choice(['if (m) {', 'while (n) {', '{'])}\n        " + inner + "\n    }\n    return 1;\nL:\n    return 0;"
    if rng.random() < .1:
        body = body.replace("    int ", "    " + chain(rng, c, v, k) + "\n    int ", 1)
    if rng.random() < .05:
        body = body.replace("foo", "asm", 1)
    return [func(rng, body), "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"constant_flag_hoist.variants": variants}
