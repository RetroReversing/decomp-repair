"""Generators for old_value_save_compound (tests/module_diff.py): `t = F; u = t; t = t + K; G = u; F = t;` runs in their split and plain spellings."""
from . import common


def field(rng, which):
    return rng.choice([f"M2C_FIELD(arg0, s32 *, {which})", f"M2C_FIELD(arg0, s32 *, {which})", f"arg0->{'angle' if which == '0x1C' else 'previous'}",
                       f"arg0[{0 if which == '0x1C' else 1}]", f"*(s32 *)((char *) arg0 + {which})", "gGlobal" if which == "0x40" else f"M2C_FIELD(arg0, s32 *, {which})"])


def args(rng):
    t, u = "temp_v1_2", "temp_v1_2_old"
    load = field(rng, "0x1C")
    dest = field(rng, "0x40")
    k = rng.choice(["0x800", "4", "step", "-1", "0x10U"])
    op = rng.choice(["+", "-"])
    shape = rng.random()
    cast = rng.choice(["", "(s32) ", "(u32) "])
    if shape < .4:
        run = [f"{t} = {cast}{load};", f"{u} = {t};", rng.choice([f"{t} = {t} {op} {k};", f"{t} {op}= {k};"]), f"{dest} = {u};", f"{load} = {t};"]
    elif shape < .7:
        run = [f"{t} = {cast}{load};", f"{dest} = {t};", rng.choice([f"{load} = (s32) ({t} {op} {k});", f"{load} = {t} {op} {k};"])]
    elif shape < .85:
        run = [f"{t} = {load};", f"{u} = {t};", f"{u} = {u} {op} {k};", f"{dest} = {t};", f"{load} = {u};"]
    else:
        run = [f"{t} = {load};", f"g(1);", f"{dest} = {t};", f"{load} = {t} + {k};"]
    if rng.random() < .1:
        run.insert(rng.randint(0, len(run)), rng.choice(["g(2);", f"{t}++;", "x = 1;"]))
    decls = [f"s32 {t};", f"s32 {u};"]
    if rng.random() < .05:
        decls.append(f"s32 *p = &{u};")
    tail = rng.choice(["", "", f"g({u});", f"g({t});"])
    ind = "    "
    body = "\n".join(ind + d for d in decls) + "\n" + "\n".join(ind + s for s in run) + ("\n" + ind + tail if tail else "")
    pre = rng.choice(["", "extern s32 gGlobal;\n"])
    src = f"{pre}void f(void *arg0, s32 step) {{\n{body}\n}}\n"
    if rng.random() < .05:
        src = src.replace("f(void", "f(volatile void", 1)
    return [src, rng.choice(["f"] * 24 + ["other"])]


FUNCTIONS = {"old_value_save_compound.variants": args}
