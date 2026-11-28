"""Generators for index_sum_order (tests/module_diff.py): subscripts with two-term sums and parenthesised pointer sums with
three terms, with calls, assignments, differences and increments as spoilers."""
import random

TERMS = ["x >> 7", "v & mask", "n", "n * 2", "i", "(a + b)", "tab[i]", "f(x)", "k = 3", "i++", "-q", "y - z", "0x10", "a->b", "x == 1", "p[i + 1]", "n >> 2"]
QUIET = TERMS[:6] + ["0x10", "a->b", "n >> 2"]


def term(rng):
    return rng.choice(QUIET if rng.random() < .8 else TERMS)


def ws(rng):
    return rng.choice([" ", " ", "", "  "])


def args(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        kind = rng.randrange(5)
        a, b, c = term(rng), term(rng), term(rng)
        w = ws(rng)
        base = rng.choice(["base", "table", "p", "arr", "1", "base + 1", "*q"])
        if kind == 0:
            lines.append(f"    r = tab[{a}{w}+{w}{b}];")
        elif kind == 1:
            lines.append(f"    r = ({base}{w}+{w}{a}{w}+{w}{b})[i];")
        elif kind == 2:
            lines.append(f"    r = ({base} + {a} + {b} + {c})[i];")
        elif kind == 3:
            lines.append(f"    tab[{a} + {b}] = ({base} + {a} + {b})[{c} + {a}];")
        else:
            lines.append(f"    r = x[{a}];  /* [{b} + {c}] */ y = (tab)[{a}+{b}];")
    body = "\n".join(lines)
    src = f"int func_80001(int x) {{\n{body}\n    return r;\n}}\n"
    if rng.random() < .05:
        src = src.replace("int r", "x")
    if rng.random() < .05:
        src = "#define M 1\n" + src.replace("    return", "#if 1\n    return")
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"index_sum_order.variants": args}
