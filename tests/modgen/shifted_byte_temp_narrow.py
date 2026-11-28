"""Generators for shifted_byte_temp_narrow (tests/module_diff.py): byte temporaries read from arrays, shifted left and combined."""
from . import common

TYPES = ["u32", "s32", "int", "unsigned int", "unsigned", "u16", "u8"]


def temp(rng, v, lo, k):
    kind = rng.choice(["a", "a", "a", "b", "c"])
    arr = rng.choice(["q", "p->d", "buf.x"])
    ind = "    "
    read = f"{ind}{v} = {arr}[{k}];" if rng.random() < .93 else f"{ind}{v} = {arr}[{k}] + 1;"
    n = rng.choice(["8", "8", "8", "4", "9", "0"])
    shift = {"a": f"{ind}{v} <<= {n};", "b": f"{ind}{v} = {v} << {n};", "c": f"{ind}x = ({v} <<= {n}), 1;"}[kind]
    use = rng.choice([f"{ind}y = {v} + {lo};", f"{ind}y = {v} | {lo};", f"{ind}y = {v} + {lo}; z = {v};", f"{ind}if ({v} == 1) y = 0;", f"{ind}foo(&{v});"])
    return [read, shift, use]


def source(rng):
    vs = rng.sample(["hi", "yHigh", "t", "xHigh"], rng.randint(1, 3))
    out = ["void f(u8 *q) {"]
    for v in vs:
        decl = f"    {rng.choice(TYPES[:5] * 3 + TYPES)} {v};" if rng.random() < .93 else f"{rng.choice(['  ', '\t'])}{rng.choice(TYPES)}  {v} ;"
        out.append(decl)
    out.append("    u32 yLow;")
    for i, v in enumerate(vs):
        out += temp(rng, v, "yLow", i)
        if rng.random() < .15:
            out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"shifted_byte_temp_narrow.variants": variants}
