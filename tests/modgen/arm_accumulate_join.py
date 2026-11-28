"""Generators for arm_accumulate_join (tests/module_diff.py)."""
from . import common


def variants(rng):
    acc = rng.choice(["var_a3", "total"])
    cnt = rng.choice(["var_v1", "i"])
    tb = rng.choice(["s32", "u32", "s16", "u8", "int"])
    decls = [f"    {tb} {acc};"]
    if rng.random() < .9:
        decls.append(f"    {rng.choice(['u8', 'u8', 's32'])} {cnt};")
    decls += ["    s32 temp_v0;", rng.choice(["    u8 temp_a2;", "    s32 value;", "    int arm_value;", ""])]
    other = rng.choice([acc, acc, acc, cnt])
    cond = rng.choice(["(temp_a2 == 4) || (temp_a2 == 6)", "arg0 > 0", f"{acc} > 3" if rng.random() < .1 else "x"])
    e1, e2 = rng.choice(["*(D_80100A8C + temp_v0)", "temp_v0", "5"]), rng.choice(["*(D_80100A48 + temp_v0)", "7", f"{acc} + 1" if rng.random() < .1 else "3"])
    arms = f"if ({cond}) {{\n var_x{{}} += {e1};\n}} else {{\n {other} += {e2};\n}}"
    arms = f"if ({cond}) {{\n{acc} += {e1};\n}} else {{\n{other} += {e2};\n}}" if True else arms
    ind = rng.choice(["    ", "        "])
    arms = "\n".join(ind + ln for ln in arms.split("\n"))
    tail = rng.choice([f"return ({acc} & 0xFF) + arg1;", f"return {acc} + arg1;", f"return ({acc} & 0xff) + ({cnt} & 0XFF);"])
    body = [f"    {cnt} = 0;", f"    {acc} = 0;"] if rng.random() < .7 else [f"    {acc} = 0;", f"    {cnt} = 0;"]
    mid = [f"    temp_v0 = {cnt} & 0xFF;", arms, f"    {cnt} += 1;"]
    if rng.random() < .1:
        mid.insert(1, f"    {cnt}++;")
    if rng.random() < .1:
        mid.append(f"    x = {acc};")
    if rng.random() < .1:
        mid.append(f"    {cnt};")
    wrap = rng.random() < .8
    if wrap:
        mid = ["    do {"] + mid + ["    } while ((" + cnt + " & 0xFF) < arg0);"]
    src = "s32 f(s32 arg0, s32 arg1) {\n" + "\n".join(d for d in decls if d) + "\n\n" + "\n".join(body + mid) + f"\n    {tail}\n}}\n"
    if rng.random() < .1:
        src = common.c_text(rng, 2) + src
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"arm_accumulate_join.variants": variants}
