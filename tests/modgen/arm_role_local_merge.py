"""Generators for arm_role_local_merge.variants: a switch whose arms each keep a local set to one shared expression."""

EXPRS = ["w & 0x1F", "w >> 3", "(w >> 8) & 0xFF", "a + b", "w  &  0x1F"]


def variants(rng):
    names = rng.sample(["r", "r_b1", "r_b2", "idx", "lo", "t0"], rng.randint(2, 4))
    ty = [rng.choice(["s32", "u8", "int", "unsigned int"]) if rng.random() < .2 else "s32" for _ in names]
    if rng.random() < .8:
        ty = [ty[0]] * len(names)
    decls = "".join(f"    {t} {n};\n" for t, n in zip(ty, names))
    if rng.random() < .1:
        decls += "    s32 unrelated;\n"
    shared = rng.choice(EXPRS)
    arms = []
    for k in range(rng.randint(2, 5)):
        v = rng.choice(names) if rng.random() < .85 else names[0]
        e = shared if rng.random() < .8 else rng.choice(EXPRS)
        extra = rng.choice(["", f"        use({v});\n", f"        {v} += 1;\n", f"        foo(&{v});\n", f"        x = {v} + 1;\n"])
        first = rng.choice([f"        {v} = {e};\n"] * 8 + [f"        use({v});\n        {v} = {e};\n", f"        {v} = {v} + {e};\n"])
        end = rng.choice(["        break;\n"] * 8 + ["        return 1;\n", "", "        return;\n"])
        label = rng.choice([f"case {k}:", f"case {k + 4}: {{", "default:"] if k == 3 else [f"case {k}:"])
        close = "    }\n" if label.endswith("{") else ""
        arms.append(f"    {label}\n{first}{extra}{end}{close}")
    nested = ""
    if rng.random() < .15:
        nested = "    case 9:\n        switch (z) {\n        case 1:\n            q = 1;\n            break;\n        }\n        break;\n"
    sw = f"    switch (w >> 4) {{\n{''.join(arms)}{nested}    }}\n"
    if rng.random() < .05:
        sw = sw.replace("switch (", "switch (((", 1)
    body = decls + sw
    if rng.random() < .05:
        body += "    goto out;\n"
    src = f"s32 f(s32 w, s32 a, s32 b) {{\n{body}    return 0;\n}}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"arm_role_local_merge.variants": variants}
