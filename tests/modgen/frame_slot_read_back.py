"""Generators for frame_slot_read_back (tests/module_diff.py): a local array, `t = E; sp0[0] = t;` and later reads of `t`."""
from . import common


def cases(rng):
    arr = rng.choice(["sp0", "buf", "sp10"])
    lines = ["void f(s32 acc) {", f"    s32 {arr}[4];", "    s32 t, u;"]
    if rng.random() < .2:
        lines.append(rng.choice(["    s32 t[2];", f"    s32 other[];", f"    return {arr}[1];"]))
    for k in range(rng.randint(1, 3)):
        t = rng.choice(["t", "t", "u"])
        lines.append(f"    {t} = acc >> {12 + k};")
        if rng.random() < .1:
            lines.append(f"    {t} += 1;")
        lines.append(f"    {arr}[{rng.choice(['0', '1', '0x2', '3'])}] = {t};")
        for _ in range(rng.randint(0, 3)):
            lines.append(rng.choice([f"    x = G * {t};", f"    y = {t} + 1;", f"    h(&{t});", f"    g({t}, {arr}[0]);", f"    {arr}[0] = 5;",
                                     f"    {arr}[1] += {t};", f"    h(&{arr});", "    j();", f"    return {t};", common.c_text(rng, 3)]))
    lines.append("}")
    return ["\n".join(lines), "f" if rng.random() < .95 else "q"]


FUNCTIONS = {"frame_slot_read_back.variants": cases}
