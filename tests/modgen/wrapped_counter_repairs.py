"""Generators for wrapped_counter_repairs (tests/module_diff.py): wrap-around counters stepped before their test."""
from . import common

CONSTS = ["0x77", "0x77", "119", "0x10", "5", "0", "1", "010", "0xFF", "7U"]


def source(rng):
    ind = "    "
    out = ["void f(s32 a) {"]
    if rng.random() < .6:
        out += [ind + "s32 i;", ind + "s32 j;", ""]
    out.append(ind + "a = 1;")
    wrap = rng.choice(CONSTS)
    for _ in range(rng.randint(1, 3)):
        v = rng.choice(["i", "j", "a"])
        op = rng.choice(["-", "-", "+"])
        cmp = rng.choice(["<=", "<", ">=", ">"] if rng.random() < .3 else (["<=", "<"] if op == "-" else [">=", ">"]))
        bound = rng.choice(["0", "0", "1", "0x1", wrap])
        i = ind if rng.random() < .9 else "\t"
        out.append(f"{i}{v} {op}= 1;")
        out.append(f"{i}if ({v} {cmp} {bound}) {{")
        out.append(f"{i}    {v} = {rng.choice([wrap, wrap, 3])};")
        out.append(f"{i}}}")
        if rng.random() < .5:
            out.append(f"{ind}b[{wrap}] = {rng.choice([wrap, '2'])};")
        if rng.random() < .1:
            out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"wrapped_counter_repairs.variants": variants}
