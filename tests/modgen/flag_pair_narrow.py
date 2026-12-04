"""Generators for flag_pair_narrow (tests/module_diff.py): `t = flag & mask; flag = t;` with word-sized or char-sized locals."""
from . import wave90a_shapes as w

TYPES = ["s32", "int", "long", "u32", "unsigned int", "unsigned", "signed int", "char", "s8", "u8", "u16", "float"]


def args(rng):
    name = w.pick_name(rng)
    flag, temp = rng.sample(["flag", "state", "t", "temp_v0", "mask_v"], 2)
    decls = []
    ft, tt = rng.choice(TYPES[:7] * 3 + TYPES), rng.choice(TYPES[:7] * 3 + TYPES)
    if rng.random() < .1:
        ft = "s32"
        tt = "s32"
    decls.append(f"{ft} {flag};")
    decls.append(f"{tt} {temp};")
    if rng.random() < .1:
        decls.pop(rng.randrange(2))
    first = f"{temp} = {flag} & {rng.choice(['0xFD', 'x', '~4', '3 | y'])};"
    second = f"{flag} = {temp};"
    k = rng.random()
    if k < .06:
        second = f"{flag} = {temp} + 1;"
    elif k < .1:
        first = f"{temp} = {temp} & 1;"
    elif k < .13:
        first = f"{temp} = {flag} | 2;"
    stmts = [first, second, "if (" + temp + " == 0)", "{", "    x = 1;", "}"]
    stmts = w.sprinkle(rng, stmts) if rng.random() < .3 else stmts
    if rng.random() < .12:
        stmts.insert(0, f"func(&{flag});")
    if rng.random() < .08:
        stmts.insert(0, f"p = (u8 *) &{temp};")
    if rng.random() < .06:
        stmts.insert(0, f"x = a & &{flag};")
    src = w.func(rng, name, decls, stmts)
    if rng.random() < .05:
        src = src.replace("    " + second, "    " + second + " x = 1;", 1)
    return [src, w.target(rng, name)]


FUNCTIONS = {"flag_pair_narrow.variants": args}
