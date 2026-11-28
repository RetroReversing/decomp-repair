"""Generators for or_constant_lead (tests/module_diff.py): packed-word assignments with a `|` chain and one constant."""

FIELDS = ["(n << 12)", "((n & 127) << 1)", "x", "(a | b)", "(((n & 127) << 1) | 0x01000000)", "p->w", "arr[i]", "f(a, b)", "((a & 1) | 2)"]
CONSTS = ["0x01000000", "0x1", "7", "0xFF000000U", "012", "10u", "0X10L"]


def rhs(rng):
    terms = [rng.choice(FIELDS) for _ in range(rng.randint(1, 3))]
    if rng.random() < .9:
        terms.insert(rng.randint(0, len(terms)), rng.choice(CONSTS))
    if rng.random() < .1:
        terms.insert(rng.randint(0, len(terms)), rng.choice(CONSTS))
    r = " | ".join(terms) if rng.random() < .85 else "|".join(terms)
    k = rng.random()
    if k < .08:
        r = "(" + r + ")"
    elif k < .12:
        r = r + " || y"
    elif k < .16:
        r = "c ? " + r + " : 0"
    elif k < .2:
        r = "(" + r + ") | q"
    return r


def args(rng):
    lines = []
    for _ in range(rng.randint(1, 5)):
        lhs = rng.choice(["gfx->w0", "w", "*p", "t[1]", "gfx->w0", "v.x"])
        lines.append(f"    {lhs} = {rhs(rng)};")
    if rng.random() < .3:
        lines.append(lines[0])
    src = "void f(void) {\n" + "\n".join(lines) + "\n}\n"
    return [rng.choice(["", "int g;\n"]) + src, rng.choice(["f"] * 14 + ["h"])]


FUNCTIONS = {"or_constant_lead.variants": args}
