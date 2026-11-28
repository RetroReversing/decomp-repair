"""Generators for byte_sign_test (tests/module_diff.py)."""
NAME = "func_80001234"


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        v = rng.choice(["n", "cnt", "t", "k"])
        ty = rng.choice(["u8", "s8", "unsigned char", "signed char", "u16", "s16", "unsigned short", "short", "u32"])
        lines.append("    %s %s;" % (ty, v))
        for _ in range(rng.randint(0, 2)):
            mask = rng.choice(["0x80", "128", "0x8000", "32768", "0x8000U", "0x40"])
            neg = rng.choice(["", "", "!"])
            form = rng.choice(["if (%s%s & %s) {", "if (%s(%s & %s)) {", "if ( %s ( %s & %s ) ) {", "if (%s%s & %s && x) {", "x = %s%s & %s;"])
            lines.append("    " + form % (neg, v, mask) + ("\n        y = 1;\n    }" if form.startswith("if") else ""))
        if rng.random() < .3:
            lines.append("    %s = *(u8 *) p - 1;" % v)
    src = "void %s(u8 *p) {\n%s\n}\n" % (NAME, "\n".join(lines))
    if rng.random() < .1:
        src = "#define X\n" + src
    return [src, NAME if rng.random() < .95 else "zz", rng.choice(["mips", "mips", "mips", "arm", ""])]


FUNCTIONS = {"byte_sign_test.variants": variants}
