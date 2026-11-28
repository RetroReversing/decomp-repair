"""Generators for shift_pair_return_cast (tests/module_diff.py): m2c's `v = x << 0x10; ... return v >> 0x10;`."""
from . import common


def variants(rng):
    sh = rng.choice(["0x10", "16", "0x18", "24"])
    rsh = sh if rng.random() < .85 else rng.choice(["0x10", "16", "0x18", "24", "8"])
    v = rng.choice(["temp_v0", "v", "ret"])
    xs = [rng.choice(["var_a0", "arg0"])] * rng.randint(1, 3)
    if rng.random() < .1:
        xs[-1] = "other"
    n = len(xs)
    lines = [f"    s32 {v};"] if rng.random() < .9 else ["    int k;"]
    for i, x in enumerate(xs):
        stmt = f"    {v} = {x} << {sh};"
        if rng.random() < .1:
            stmt = f"    {v} = {x} <<{sh} ;"
        lines.append(stmt)
        if rng.random() < .3:
            lines.append("    " + common.c_text(rng, 3))
    if rng.random() < .1:
        lines.append(f"    {v} = 1;")
    ret = f"    return {v} >> {rsh};"
    lines.append(ret)
    if rng.random() < .1:
        lines.append(f"    return {v} >> {rsh};")
    src = "s16 f(s32 arg0) {\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src = "int g(void) { return a >> 16; }\n" + src
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"shift_pair_return_cast.variants": variants}
