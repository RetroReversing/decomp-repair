"""Generators for nested_row_pointer_local (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    tbl = rng.choice(["TABLE", "ROWS", "tbl"])
    decl = rng.choice([f"extern u8 *{tbl}[];", f"extern const u8 * {tbl}[4];", f"extern struct Row *{tbl}[ 3 ];", f"extern unsigned  char *{tbl}[];", f"extern u8 {tbl}[];"])
    idx = rng.choice(["GLOBAL", "g", "o->k", "f(x)", "i++", "a = 1", "2"])
    stmt = rng.choice([
        f"row = &o->rows[{tbl}[{idx}][o->kind * 2]];",
        f"row = &o->rows[ {tbl}[{idx}] [o->kind]];",
        f"if (x) row = {tbl}[{idx}][1];",
        f"x = {tbl}[{idx}];",
        f"y = {tbl}[{idx}][k] + {tbl}[{idx}][j];",
        f"x = a.{tbl}[{idx}][2];",
        f"q = g({tbl}[{idx}][2]);",
    ])
    body = ["    " + stmt]
    if rng.random() < .2:
        body.insert(0, f"    {tbl}_row = 0;")
    if rng.random() < .3:
        body.append("    " + common.c_text(rng, 4))
    where = rng.random()
    pre, hdr = "", ""
    if where < .45:
        pre = decl + "\n"
    elif where < .85:
        hdr = decl
    return [func(rng, "\n".join(body), pre=pre), rng.choice(["func_80001234"] * 19 + ["missing"]), hdr]


FUNCTIONS = {"nested_row_pointer_local.variants": variants}
