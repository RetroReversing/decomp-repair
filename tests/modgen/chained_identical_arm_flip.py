"""Generators for chained_identical_arm_flip (tests/module_diff.py): an `else if` whose two arms repeat each other."""


def args(rng):
    cond = rng.choice(["!(gFlags & 1)", "gFlags", "!gFlags", "a->b", "!a->b", "x != 0", "!x", "!(a) && b", "!(x)", "p[1]", "!p[1]", "!  ( y )"])
    inner = rng.choice(["same()", "g(1)", "!k", "y == 2"])
    x = rng.choice(["color = gTable + 9;", "{ a = 1; b = 2; }", "return 1;"])
    y = rng.choice(["color = gTable + 1;", "{ a = 3; }", "foo(a, b);", "if (z) { q = 1; }"])
    y2 = y if rng.random() < .8 else y.replace("1", "2", 1) if rng.random() < .5 else " ".join(y.split()) + " "
    wrap = lambda t: t if t.startswith("{") else rng.choice([t, "{ " + t + " }", "{\n        " + t + "\n    }"])
    chain = f"if ({cond}) {wrap(x)} else if ({inner}) {wrap(y)} else {wrap(y2)}"
    pre = rng.choice(["", "    a = 0;\n", "    if (k) {\n        w = 1;\n    }\n"])
    post = rng.choice(["", "    *out = color;\n"])
    body = f"    {chain}\n"
    if rng.random() < .3:
        body = f"    if (m) {{\n        {chain}\n    }}\n"
    extra = ""
    r = rng.random()
    if r < .08:
        extra = "    while (*out) { a++; }\n"
    elif r < .12:
        extra = "#define Q 1\n"
    src = "extern u32 gFlags;\nextern u32 gTable[];\n\nvoid pick(u32 **out) {\n    u32 *color;\n" + pre + body + post + extra + "}\n"
    return [src, rng.choice(["pick"] * 25 + ["nope"])]


FUNCTIONS = {"chained_identical_arm_flip.variants": args}
