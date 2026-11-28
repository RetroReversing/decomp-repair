"""Generators for computed_compare_flip (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "ease", "f"]
LOADS = ["p[4]", "p->x", "p[i]", "q->vel", "p [ 2 ]", "p->y"]
COMPUTED = ["limit - 2", "w + 0x4000", "a+1", "b - 0x10u"]
CASTS = ["(s16) w", "(s16) (w + 0x4000)", "(u8)w", "(s8) (a - 3)"]
FIELDS = ["M2C_FIELD(p, s16 *, 0x14)", "*(s16 *)p", "*(s32 *)((u8 *)p + 8)"]
OPS = ["<", ">", "<=", ">=", "==", "!="]
VALUES = ["d", "1", "d * 2", "d + e", "f(d)", "d++", "x = 1", "(a + b) * c", "s32 d", "a ? b : c", "g(1) + 1", "d == 1", "u8", "-d"]


def comparison(rng):
    kind = rng.randint(0, 3)
    op = rng.choice(OPS)
    if kind == 0:
        l, r = rng.choice(COMPUTED), rng.choice(LOADS)
    elif kind == 1:
        l, r = rng.choice(LOADS), rng.choice(COMPUTED)
    elif kind == 2:
        l, r = rng.choice(CASTS), rng.choice(LOADS + FIELDS)
    else:
        l, r = rng.choice(LOADS + FIELDS), rng.choice(CASTS)
    cond = f"{l} {op} {r}"
    return rng.choice([f"if ({cond}) {{ x = 1; }}", f"if (c && {cond}) x = 2;", f"while (({cond}) || d) y();", f"if (a & {cond} ) z();", f"if (x {cond}) q();"])


def compound(rng):
    lv = rng.choice(LOADS + ["*p", "* q", "x", "p->x"])
    return f"{lv} += {rng.choice(VALUES)};"


def function(rng, name):
    body = [rng.choice([comparison, comparison, compound, compound, lambda r: common.c_text(r, 4)])(rng) for _ in range(rng.randint(1, 5))]
    return "void %s(void) {\n  %s\n}\n" % (name, "\n  ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"computed_compare_flip.variants": variants}
