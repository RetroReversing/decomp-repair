"""Generators for float_negation_branch_order (tests/module_diff.py): `v = x; if (!(x > 0.0f)) { v = -x; }` and the explicit-else spelling on f32 locals,
with target assembly carrying (or missing) c.lt.s / bc1t / neg.s, and the refusals (volatile, shadowing, an else after, macros, comments)."""
NAME = "func_80001234"
ASM = ["c.lt.s $f0, $f2", "bc1t .L1", "neg.s $f4, $f0"]


def variants(rng):
    asm = "\n".join(a for a in ASM if rng.random() < .95) + "\nnop\n"
    ind = rng.choice(["    ", "  ", "\t"])
    n = rng.choice([1, 1, 2, 3, 10])
    names = rng.sample(["v", "x", "y", "z", "w", "t", "u", "q", "r", "s", "a"], 2 * min(n, 5))
    decls = "".join(f"{ind}f32 {nm};\n" for nm in names)
    if rng.random() < .1:
        decls = decls.replace("f32", "volatile f32", 1)
    if rng.random() < .1:
        decls = decls.replace(f"f32 {names[0]};", f"f32 {names[0]};\n{ind}f32 {names[0]};", 1)
    body = ""
    for k in range(n):
        dst, src = names[(2 * k) % len(names)], names[(2 * k + 1) % len(names)]
        if k >= 5 and rng.random() < .5:
            dst, src = names[0], names[1]
        if rng.random() < .05:
            dst = src
        form = rng.choice(["plain", "plain", "explicit", "plain"])
        if form == "plain":
            cmp = rng.choice(["0.0f", "0.0F"]) if rng.random() < .95 else "1.0f"
            body += f"{ind}{dst} = {src};\n{ind}if (!({src} > {cmp})) {{\n{ind}    {dst} = -{src};\n{ind}}}\n"
        else:
            body += f"{ind}{dst} = -{src};\n{ind}if ({src} > 0.0f) {{\n{ind}    {dst} = {src};\n{ind}}}\n"
        r = rng.random()
        if r < .05:
            body = body.rstrip("\n") + " else {\n" + f"{ind}    g();\n{ind}}}\n"
        elif r < .08:
            body = body.replace("{\n", "{ /* c */\n", 1)
        elif r < .1:
            body += f"{ind}h(&{dst});\n"
    src = f"void {NAME}(f32 p) {{\n{decls}{body}}}\n"
    if rng.random() < .05:
        src = src.replace("f32 ", "float ", 1)
    header = rng.choice([""] * 8 + ["#define f32 float\n", f"#define {names[0]} 1\n", "typedef volatile f32 vf32;\n"])
    return [src, NAME if rng.random() < .96 else "zz", asm, header]


FUNCTIONS = {"float_negation_branch_order.variants": variants}
