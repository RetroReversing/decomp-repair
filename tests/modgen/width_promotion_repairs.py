"""Generators for width_promotion_repairs.variants (tests/module_diff.py): m2c-style narrow returns and locals."""
NARROW = ["u8", "s8", "u16", "s16", "unsigned char", "signed char", "char", "unsigned short", "short", "unsigned  char"]


def variants(rng):
    ret = rng.choice(NARROW) if rng.random() < .92 else "s32"
    star = rng.choice(["", "", "", " ", " *", "*"])
    name = rng.choice(["func_80001000", "calc", "ns::calc", "other"]) if rng.random() < .97 else "calc"
    short = name.split("::")[-1]
    lines = []
    for _ in range(rng.randint(0, 4)):
        t = ret if rng.random() < .6 else rng.choice(NARROW + ["s32"])
        init = rng.choice(["", "", " = 0", "= 1", " = a + 2", " = (b & 3)"])
        lines.append("%s%s %s%s;" % (rng.choice(["    ", "    ", "\t", "", "  "]), t, rng.choice(["var_a0", "temp", "x", "y1"]), init))
    lines.append("    var_a0 = (var_a0 << 1) + a;")
    body = "\n".join(lines)
    src = "%s%s%s(s32 a)\n{\n%s\n    return var_a0;\n}\n" % (ret, rng.choice([" ", "  ", "\n"]) if not star else star, short, body)
    if rng.random() < .1:
        src = "int other(void)\n{\n    return 0;\n}\n" + src
    return [src, name if rng.random() < .93 else "nope"]


FUNCTIONS = {"width_promotion_repairs.variants": variants}
