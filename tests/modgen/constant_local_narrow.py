"""Generators for constant_local_narrow (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

VALUES = ["0", "2", "0x50", "0xA0", "-1", "- 1", "300", "0x1FF", "70000", "-129", "255", "0xFFFF", "128", "010", "0", "1", "-0x80", "x", "f()", "a + 1", "0X7f"]


def variants(rng):
    var = rng.choice(["temp", "v", "mode"])
    ty = rng.choice(["s32", "s32", "int", "u32", "s16", "f32"])
    init = rng.choice(["", "", " = 0", " = 5", " = -3", " = x"])
    body = [f"{ty} {var}{init};"]
    for _ in range(rng.randint(0, 4)):
        v = rng.choice(VALUES)
        body.append(rng.choice([f"case 1: {var} = {v}; break;", f"{var} = {v};", f"{var}={v};", f"if (c) {var} = {v};"]))
    if rng.random() < .2:
        body.append(rng.choice([f"f(&{var});", f"{var}++;", f"{var} += 1;", f"--{var};", f"y = {var} == 3;", f"{var} <<= 2;", f"s32 {var};"]))
    if rng.random() < .3:
        body.append(rng.choice(["s32 other = 3;", "u32 count;", "int k = 0;"]))
        body.append(f"other = {rng.choice(VALUES)};")
    if rng.random() < .05:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name]


FUNCTIONS = {"constant_local_narrow.variants": variants}
