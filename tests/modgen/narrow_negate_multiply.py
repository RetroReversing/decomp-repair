"""Generators for narrow_negate_multiply (tests/module_diff.py): `p->dir = -p->dir;` and `p->dir *= -1;` statements."""
from . import common


def place(rng):
    return rng.choice(["p->dir", "dir", "a[1]", "p . dir", "s->f[i].g", "q->x[0x10]", "*p", "v.w", "a[ n ]", "x->y->z"])


def stmt(rng):
    pl = place(rng)
    kind = rng.random()
    if kind < .4:
        return f"{pl} = -{pl};" if rng.random() < .85 else f"{pl} = - {pl.replace(' ', '')};"
    if kind < .8:
        return f"{pl} *= -1;" if rng.random() < .85 else f"{pl} *= - 1 ;"
    return rng.choice([f"{pl} = -{place(rng)};", f"{pl} *= -2;", f"x{pl} = -{pl};", f"{pl} += 1;"])


def source(rng):
    parts = []
    for _ in range(rng.randint(1, 5)):
        prefix = rng.choice(["    ", "    ", "    if (c) ", "    (s8) ", "    else ", "    ", "    case 1: ", "    foo(); ", "    {", "    }"])
        parts.append(prefix + stmt(rng))
        if rng.random() < .2:
            parts.append(common.c_text(rng, 4))
    body = "\n".join(parts)
    pre = rng.choice(["", "", "#define A 1\n", "// -x\n"])
    return pre + "void f(struct S *p) {\n" + body + "\n}\n" + rng.choice(["", "void g(void) { p->dir = -p->dir; }\n"])


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["missing"])]


FUNCTIONS = {"narrow_negate_multiply.variants": variants}
