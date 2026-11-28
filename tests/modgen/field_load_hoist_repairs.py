"""Generators for field_load_hoist_repairs.variants: m2c functions with a pointer-field read inside an `if`."""
import random

BASES = ["arg0", "arg1", "obj", "temp_v0"]
TYPES = ["void **", "s32 *", "u8 *", "struct S **", "void * *"]
OFFS = ["0x6C", "0x20", "8", "0x4", "0x1c"]


def load(rng, base):
    return f"M2C_FIELD({base}, {rng.choice(TYPES)}, {rng.choice(OFFS)})"


def stmt(rng, base, other):
    ld = load(rng, base)
    return rng.choice([
        f"temp = {ld};", f"func_80001000({ld});", f"{ld} = 0;", f"{ld} += 4;", f"{ld}++;", f"p = &{ld};", f"temp = *{ld};",
        f"{ld} = {ld} + 1;", f"y = {load(rng, other)};", f"if ({ld} == 0) {{ y = 1; }}", f"return {ld};", f"temp = {ld} && {ld};",
        f"temp = a & {ld};", f"temp = a && &{ld};",
    ])


def cond(rng, base, other):
    r = rng.random()
    if r < .45:
        return f"{load(rng, other)} != 0"
    if r < .7:
        return f"(a = 1, {load(rng, base)} != 0)"
    if r < .85:
        return f"(({other}->n = 2) != 0) || ({load(rng, base)} != NULL)"
    return f"{other} == 0"


def variants(rng):
    base, other = rng.sample(BASES, 2)
    params = rng.choice([f"s32 {base}, s32 {other}", f"void *{base}, void *{other}", f"{base}, {other}", f"s32 {other}"])
    ifs = []
    for _ in range(rng.randint(1, 4)):
        ind = rng.choice(["    ", "    ", "  ", "\t"])
        c = cond(rng, base, other)
        b = "\n".join(f"{ind}    {stmt(rng, base, other)}" for _ in range(rng.randint(0, 3)))
        sep = rng.choice([" ", "\n" + ind, "  ", " /* c */ "]) if rng.random() < .1 else " "
        ifs.append(f"{ind}if ({c}){sep}{{\n{b}\n{ind}}}")
    pre = rng.choice(["", f"    {base} = 0;\n", f"    {load(rng, base)} = 3;\n", "    int a;\n"])
    body = pre + "\n".join(ifs) + "\n"
    if rng.random() < .05:
        body = body.replace("if (", "if(", 1)
    if rng.random() < .04:
        body += "    __repair_hoisted = 1;\n"
    if rng.random() < .03:
        body = body.replace("}", "", 1)
    src = f"void f({params}) {{\n{body}}}\n"
    if rng.random() < .1:
        src = "int g(int);\n" + src
    return [src, rng.choice(["f"] * 25 + ["g", "h"])]


FUNCTIONS = {"field_load_hoist_repairs.variants": variants}
