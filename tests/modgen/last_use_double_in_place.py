"""Generators for last_use_double_in_place (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    v = rng.choice(["w", "tmp", "val"])
    body = []
    if rng.random() < .95:
        body.append(rng.choice([f"s32 {v};", f"u16 {v};", f"int {v};", f"s32 {v};", f"float {v};"]))
    if rng.random() < .1:
        body.append("volatile int q;" if rng.random() < .3 else "int z;")
    if rng.random() < .95:
        body.append(f"{v} = {rng.choice(['a[0]', 'x + 1', 'f(y)'])};")
    inner = []
    sh = rng.choice([f"({v} * 2)", f"({v} << 1)", f"( {v}*2 )", f"({v}<<1)", f"({v}<<1)", f"({v} * 2)", f"({v} * 3)"])
    st = rng.choice([f"out = {sh} & 0xFFE;"] * 5 + [f"out = {sh} + {sh};", f"out = {sh} + {v};", f"g({sh});"])
    inner.append(st)
    if rng.random() < .08:
        inner.append(f"y = {v};")
    if rng.random() < .1:
        inner.append(f"x = ({rng.choice(['p', 'q'])} * 2);")
    if rng.random() < .2:
        body.append("if (c) {")
        body.extend(inner)
        body.append("}")
    else:
        body.extend(inner)
    if rng.random() < .1:
        body.append(f"r = {v};")
    if rng.random() < .05:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name]


FUNCTIONS = {"last_use_double_in_place.variants": variants}
