"""Generators for rmw_user_local_steps (tests/module_diff.py)."""
NAME = "func_80001234"
MASKS = ["0xFFFF0FFF", "0xFF", "~0xFC", "-1", "0x00FFu", "~(0x3)", "255", "0xFFFFFFF0UL", "~ 0x10", "-0x10"]
BITS = ["0x7000", "0x10", "1", "0x80000000", "4u", "0x0F"]


def field(rng):
    return "((Field_%s *) (((char *) %s) + %s))->v" % (rng.choice(["A", "Camera", "x_1"]), rng.choice(["p", "arg0", "base"]),
                                                       rng.choice(["0x68", "8", "0x418", "0X1C", "24"]))


def castf(rng):
    return "*((%s *) (((char *) %s) + %s))" % (rng.choice(["u32", "unsigned int", "s32"]), rng.choice(["s", "p->q", "arg0 + 4"]),
                                               rng.choice(["0x418", "4", "12"]))


def stmt(rng):
    f = field(rng) if rng.random() < .6 else castf(rng)
    m, o, m2 = rng.choice(MASKS), rng.choice(BITS), rng.choice(MASKS)
    ws = lambda s: s if rng.random() < .7 else s.replace(" ", "  ")
    cast = rng.choice(["", "", "(u32) ", "(s32)", "( u16 )"])
    form = rng.choice([
        "(%s & %s) | %s" % (f, m, o), "(%s | %s) & %s" % (f, o, m), "%s & %s" % (f, m), "%s | %s" % (f, o),
        "(%s & %s) | %s" % (f, m, o), "(%s & %s) & %s" % (f, m, m2)])
    wrap = rng.choice(["({})", "(({}))", "{}", "(({}))"]).format(form)
    g = f if rng.random() > .08 else (field(rng) if f.startswith("((") else castf(rng))
    form2 = wrap.replace(f, g, 1) if rng.random() < .1 else wrap
    ind = rng.choice(["    ", "    ", "\t", "  "])
    return ind + ws("%s = %s%s;" % (f, cast, form2))


def variants(rng):
    pre = ["    s32 a;", "    u8 *q;", "    f32 f;", "    Rec r;", "    struct S {\n        int x;\n    } s;", "    int k = 0;", "    unsigned int u;"]
    decls = rng.sample(pre, rng.randint(0, 4))
    body = []
    for _ in range(rng.randint(1, 6)):
        r = rng.random()
        if r < .55:
            body.append(stmt(rng))
        elif r < .8:
            body.append(rng.choice(["    x = y;", "    foo(p);", "    f = 1.0f;", "    a++;", "    arg0->w = 3;"]))
        elif r < .85:
            body.append("    return;")
        elif r < .9:
            body.append("    // " + field(rng) + " = 1;")
        elif r < .93:
            body.append("    rmw_value = 1;")
        else:
            body.append("    if (a) {")
    src = "void %s(void) {\n%s\n%s\n}\n" % (NAME, "\n".join(decls), "\n".join(body))
    if rng.random() < .05:
        src = src.replace("{\n", "{", 1)
    return [src, NAME if rng.random() < .95 else "nothere"]


FUNCTIONS = {"rmw_user_local_steps.variants": variants}
