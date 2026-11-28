"""Generators for switch_arm_accumulate: a switch whose arms store `v = *p + K;` with one `*p = v;` after it, with mutations."""

def arm(rng, p, v):
    k = rng.choice(["14.0f", "widths[c]", "(f32) widths[c]", "2", "a->b", "(a + b)", "arr[i + 1]", "14.0f", "widths[c]", "g(3)", "q + 1", "p", "*p", "x - y"])
    form = rng.choice([f"*{p} + {k}"] * 4 + [f"{k} + *{p}"] * 3 + [f"*{p} - {k}"] * 3 + [f"*{p}+{k}", f"{k} - *{p}", f"{k}", f"*{p}[1] + {k}"])
    return f"v = {form};" if v == "v" else f"{v} = {form};"


def args(rng):
    p = rng.choice(["x", "x", "ptr"])
    v = rng.choice(["v"] * 9 + ["w"])
    typ = rng.choice(["f32", "f32", "s32", "int"])
    ptyp = typ if rng.random() < .93 else "s16"
    n = rng.randint(2, 4)
    parts = []
    for i in range(n):
        label = f"case {rng.randint(0, 40)}:" if i else "default:"
        leave = rng.choice(["break;"] * 14 + ["return;", "goto out;"])
        body = arm(rng, p, v) if leave == "break;" else rng.choice(["foo();", ""])
        if rng.random() < .05:
            body = rng.choice(["", "foo();"])
        parts.append(f"    {label}\n        {body}\n        {leave}")
    if rng.random() < .06 and len(parts) > 2:
        parts.pop(0)
    sw = "    switch (c) {\n" + "\n".join(parts) + "\n    }"
    store = rng.choice([f"    *{p} = {v};"] * 6 + [f"*{p} = {v};", f"    *{p} = {v};\n", f"    *{p} = w;", f"    {p} = {v};"])
    extra = rng.choice([""] * 12 + [f"    {v} = 0;\n"])
    decl = f"    {typ} {v};\n"
    src = f"void f({ptyp} *{p}, s32 c) {{\n{decl}{extra}{sw}\n{store}\n    bar();\n}}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"switch_arm_accumulate.variants": args}
