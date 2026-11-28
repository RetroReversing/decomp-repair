"""Generators for masked_compare_signed_cast (tests/module_diff.py): `((x >> 2) & 7) < 2` shapes, with nested operands and refusals."""
NAME = "run"
EXPRS = ["((w >> 2) & 7)", "(w & 0xFF)", "((f(a, (b)) >> 4) & 0x1F)", "(((a) >> 1) & 3)", "(w & 0x12345)", "(w & 010)", "(w & 0)", "(x & 7  )"]


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 4)):
        e = rng.choice(EXPRS)
        op = rng.choice(["<", ">", "<=", ">=", "<<", "==", "<", ">"])
        lit = rng.choice(["2", "0x10", "3U", "1", "5u", "x"])
        pre = rng.choice(["", "", "(s16) ", "(int)", "(u32) ", "(s32)  "])
        lines.append(f"    if ({pre}{e} {op} {lit}) {{\n        g();\n    }}\n")
    src = "void " + NAME + "(void)\n{\n" + "".join(lines) + "}\n"
    if rng.random() < .03:
        src = src.replace("0xFF", "0xFF" + " " * 50)
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"masked_compare_signed_cast.variants": variants}
