"""Generators for halfword_sign_local_hoist (tests/module_diff.py): a halfword counter and its `(s16)` copies or tests."""
from . import common
from .wave3_m_common import func


def variants(rng):
    t = rng.choice(["t", "temp_s0", "var_a1"])
    n = rng.choice(["n", "temp_s3", "sign"])
    lines = [f"    u16 {t};", f"    s32 {n};", "    s32 k;"]
    lines.append(f"    {t} = M2C_FIELD(p, u16 *, 0xC);")
    if rng.random() < .6:
        lines.append(f"    M2C_FIELD(p, u16 *, 0xC) = {t} + 1;")
    if rng.random() < .5:
        lines.append(rng.choice(["    foo(1);", "    k = bar(2);", "    k = 3;", "    if (k) {\n        baz();\n    }"]))
    shape = rng.random()
    if shape < .45:
        lines.append(f"    {n} = (s16) {t};")
        lines.append(f"    if ({n} == 0xF) {{ a(); }}")
        lines.append(f"    if ({n} == 0x1E) {{ b(); }}")
    elif shape < .9:
        lines.append(f"    if ((s16) {t} == 0xF) {{ a(); }}")
        lines.append(rng.choice(["    foo(2);", "    k = 1;"]))
        lines.append(f"    if ((s16)  {t} == 0x1E) {{ b(); }}")
        if rng.random() < .3:
            lines.append(f"    k = (s16){t};")
    else:
        lines.append(f"    {n} = (s16) {t};")
    if rng.random() < .2:
        lines.insert(rng.randint(3, len(lines)), rng.choice([f"    {t} += 1;", f"    {n} = 0;", f"    foo(&{t});", f"    {t}++;", f"    {t}_s16 = 1;"]))
    if rng.random() < .1:
        lines.append(common.c_text(rng, 3))
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, "\n".join(lines)), name]


FUNCTIONS = {"halfword_sign_local_hoist.variants": variants}
