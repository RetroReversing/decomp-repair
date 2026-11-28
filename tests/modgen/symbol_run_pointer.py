"""Generators for symbol_run_pointer (tests/module_diff.py): runs of statements using `&D` through a cast or M2C_FIELD."""


def use(rng, sym):
    k = rng.random()
    off = rng.choice(["0x14", "0x18", "0", "4", "0x1C"])
    t = rng.choice(["s32", "s16", "u8"])
    if k < .45:
        return f"M2C_FIELD(&{sym}, {t} *, {off}) = {rng.choice(['0', '1', 'x'])};"
    if k < .6:
        return f"((s32 *) &{sym})[{rng.randint(0, 9)}] = 0;"
    if k < .75:
        return f"x = *(s32 *) &{sym};"
    if k < .8:
        return f"y = &{sym}[2];"
    if k < .85:
        return f"y = (&{sym})->f;"
    return f"M2C_FIELD(&{sym}, s32 *, {off}) = M2C_FIELD(&{rng.choice(['D_a', 'D_b'])}, s32 *, 4);"


def stmt(rng):
    k = rng.random()
    syms = ["D_view", "D_a", "D_b"]
    if k < .7:
        return use(rng, rng.choice(syms[:2] if rng.random() < .7 else syms))
    if k < .8:
        return rng.choice(["x = 1;", "foo(a, (b));", "y++;"])
    if k < .85:
        return "if (x) { %s }" % use(rng, "D_view")
    if k < .9:
        return rng.choice(["break;", "return;", "label:", "case 2:", "default:"])
    if k < .95:
        return "lbl: " + use(rng, "D_view")
    return "while (x) {\n        %s\n    }" % use(rng, "D_a")


def args(rng):
    lines = [stmt(rng) for _ in range(rng.randint(2, 7))]
    if rng.random() < .5:
        lines.insert(0, "switch (page) {\n    case 1:\n        M2C_FIELD(&D_view, s16 *, 0) = 1;\n        break;\n    }")
    body = "\n".join("    " + l for l in lines)
    if rng.random() < .05:
        body += "\n    s8 *__run_D_view;"
    src = "extern M2C_UNK D_view;\n\nvoid f(int page) {\n" + body + "\n}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"])]


FUNCTIONS = {"symbol_run_pointer.variants": args}
