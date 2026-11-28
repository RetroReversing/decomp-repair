"""Generators for copy_pair_read_switch: two locals each set then copied into the other, with reads naming either; spoilers break the pairing."""


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    t = rng.choice(["f32", "s32", "u16", "unsigned int", "double"])
    a, b = rng.sample(["width", "var_fs2", "h", "k", "x"], 2)
    decls = f"    {t} {a};\n    {t} {b};\n" + rng.choice(["", f"    {t} z;\n", f"    {t} {a};\n", "    register u32 r;\n"])
    body = []
    for _ in range(rng.randint(1, 4)):
        v = rng.choice(["80.0f", "160", "n + 1", "g()"])
        form = rng.choice([
            f"{a} = {v}; {b} = {a};", f"{b} = {v};\n    {a} = {b};", f"{a} = ({b} = {v});", f"{a} = ({b} = {v});",
            f"{a} = {v};", f"{a} = {b};", f"{a} += 1;", f"{b}++;", f"if (c) {{ {a} = {v}; }}",
        ] if rng.random() < .3 else [f"{a} = {v};\n    {b} = {a};", f"{b} = {v};\n    {a} = {b};", f"{a} = ({b} = {v});"])
        body.append("    " + form)
        for _ in range(rng.randint(0, 4)):
            body.append("    " + rng.choice([f"use({a});", f"use({b});", f"w = {a} + {b};", f"w = {b} * 2;", f"p = &{b};" if rng.random() < .05 else f"use({a}, {b});"]))
    if rng.random() < .2:
        body.insert(rng.randint(0, len(body)), "    switch (c) {")
        body.append("    }")
    if rng.random() < .1:
        body.insert(rng.randint(0, len(body)), "  lab:")
    src = f"void {name}(s32 c) {{\n{decls}" + "\n".join(body) + "\n}\n"
    return [src, name if rng.random() < .95 else "h"]


FUNCTIONS = {"copy_pair_read_switch.variants": args}
