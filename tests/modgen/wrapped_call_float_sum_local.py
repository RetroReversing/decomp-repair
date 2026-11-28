"""Generators for wrapped_call_float_sum_local (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    depth = rng.randint(1, 3)
    a = rng.choice(["x", "2.0f * cx - 16.0f", "(2.0f * cx - 16.0f)", "y + 1", "1.5f", "a[0]"])
    b = rng.choice(["x", "(2.0f * cx - 16.0f)", "3.0f", "z", "1e3f", "k++", "u ? 1.0f : 2.0f"])
    op = rng.choice(["+"] * 8 + ["-", "++"])
    cast = rng.choice(["(u16) (u32) ", "(s32) ", "(u16) (u32) (s8) ", "", "(f32) "])
    arg = f"{cast}({a} {op} {b})"
    if rng.random() < .1:
        arg = f"{cast}({a} + {b} + 2.0f)"
    call = f"g(p, {arg}, {rng.choice(['3', 'q'])});"
    if rng.random() < .05:
        call = f"g(p, {cast}({a} + {b};"
    close = " } while (0);" * (depth if rng.random() < .93 else depth + 1)
    stmt = "do { " * depth + call + close
    pre = rng.choice(["", "int sx;", "int sum;", "int sx, sum, fx;"])
    body = "    " + (pre + "\n    " if pre else "") + rng.choice(["", "switch (x) {\n    case 2:\n    "]) + stmt
    if body.count("{") > body.count("}") and "switch" in body:
        body += "\n    break;\n    }"
    if rng.random() < .1:
        body = common.c_text(rng, 2) + body
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "missing"]


FUNCTIONS = {"wrapped_call_float_sum_local.variants": variants}
