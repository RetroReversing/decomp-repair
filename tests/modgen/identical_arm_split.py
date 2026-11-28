"""Generators for identical_arm_split (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

STMTS = ["a = 0;", "b[1] = 0;", "D_80001 = D_80002;", "x->y = 3;", "p [ 2 ] = q;", "count = 0;", "s16 t;", "foo(1);", "c++;", "u8 v = (u8)w;", "r =  s +  t;", "if (z) w = 1;"]
CONDS = ["x", "a == 1", "(s32)p->q & 4", "f(x)", "a = b", "c++", "x != 0 && y", "(u8)x", "a <= b", ""]


def arm(rng):
    return [rng.choice(STMTS) for _ in range(rng.randint(1, 6))]


def guard(rng):
    a = arm(rng)
    b = list(a) if rng.random() < .9 else arm(rng)
    cond = rng.choice(CONDS[:6] if rng.random() < .3 else CONDS[:1] + CONDS[1:3] + CONDS[6:9])
    sep = rng.choice([" ", "\n", "\n    "])
    left = rng.choice(["", " "])
    return f"    if ({cond}) {{{left}{sep.join(a)} }} else {{ {sep.join(b)} }}"


def variants(rng):
    parts = [guard(rng) for _ in range(rng.randint(1, 2))]
    if rng.random() < .15:
        parts.insert(0, "    else " + guard(rng).strip())
    if rng.random() < .1:
        parts.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, "\n".join(parts)), name]


FUNCTIONS = {"identical_arm_split.variants": variants}
