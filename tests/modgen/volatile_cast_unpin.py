"""Generators for volatile_cast_unpin (tests/module_diff.py)."""
NAME = "func_80001234"
TYPES = ["s32", "u8", "unsigned int", "unsigned char", "signed short", "f32", "Foo", "u16"]


def variants(rng):
    stmts = []
    for _ in range(rng.randint(0, 5)):
        t = rng.choice(TYPES)
        stars = rng.choice(["*", " *", "**", " * *"])
        q = rng.choice(["volatile ", "volatile  ", "volatile\t", "", ""])
        k = rng.random()
        if k < .5:
            stmts.append("    *((%s%s%s) (p + 0x5C)) |= 0x5E600;" % ("(" if False else "", "(" + q + t + stars + ")", ""))
        elif k < .75:
            stmts.append("    x = *( %s%s%s )q;" % ("", "(" + q + t + stars + ")", ""))
        elif k < .9:
            stmts.append("    volatile s32 v = 1;")
        else:
            stmts.append("    y = (volatile %s);" % t)
    pre = rng.choice(["", "", "volatile s32 g;\n", "#define X 1\n"])
    body = "\n".join(stmts)
    src = pre + "void %s(u8 *p) {\n%s\n}\n" % (NAME, body)
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"volatile_cast_unpin.variants": variants}
