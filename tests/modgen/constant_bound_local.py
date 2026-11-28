"""Generators for constant_bound_local (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

CONSTS = ["0x80000000", "0x80000000U", "0x7FFFFFFF", "100", "0x100", "5u", "0xFFFFFFFF", "99999999999999"]
OPS = ["<", ">", "<=", ">=", "==", "!="]


def variants(rng):
    c = rng.choice(CONSTS)
    other = rng.choice(CONSTS) if rng.random() < .15 else c
    local = rng.choice(["start", "limit", "e2"])
    ty = rng.choice(["s32", "u32", "int", "unsigned int", "signed int", "s16", "f32"])
    decl = f"{ty} {local};" if rng.random() < .93 else ""
    cond = rng.choice([f"*e {rng.choice(OPS)} {c}", f"*e {rng.choice(OPS)} {c} && n", f"n || *e < {c}", f"*e - {c}", f"x < y"])
    body_kind = rng.choice(["e += 2;", "{ e += 2; n++; }", "{ if (z) { q(); } }", "e++;"])
    pre = rng.choice(["", "", "q();", "x = 1;", "if (k) {"])
    mid = rng.choice(["", "", f"{local} = 3;", f"y = {local};", "z();"])
    stmt = f"{local} = {other};"
    post = rng.choice(["", "x = 1;", "}", f"while (*e < {local}) e++;"])
    lines = [decl, pre, f"while ({cond}) {body_kind}", mid, stmt, post]
    if rng.random() < .1:
        lines.insert(rng.randint(0, 5), "do { a(); } while (*e < %s);" % c)
    if rng.random() < .08:
        lines.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(l for l in lines if l)), name]


FUNCTIONS = {"constant_bound_local.variants": variants}
