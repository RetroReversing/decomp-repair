"""Generators for constant_local_restore: integer locals that hold one literal."""
from . import common

TYPES = ["s32", "u32", "int", "unsigned", "s8", "u8", "char", "s16", "u16", "short", "unsigned char", "signed short", "long", "unsigned long"]
LITS = ["2", "0x7A", "-1", "255", "0xFFFFFFFF", "-129", "70000", "1u", "5L", "- 3", "0", "300", "0x80"]
HUGE = "99999999999999999999999999999999999999999"


def variants(rng):
    decls, body = [], []
    for k in range(rng.randint(1, 3)):
        name = rng.choice(["k", "one", "__repair_constant", "two"]) + (str(k) if k else "")
        ty = rng.choice(TYPES)
        lit = HUGE if rng.random() < .01 else rng.choice(LITS)
        style = rng.random()
        if style < .55:
            decls.append(f"    {ty} {name} = {lit};")
        else:
            decls.append(f"    {ty} {name};")
            body.append(f"    {name} = {lit};")
        for _ in range(rng.randint(0, 3)):
            body.append("    " + rng.choice([f"p[0] = {name};", f"p[1] = (int){name};", f"x = id & {name};", f"p[2] = {name} + 1;",
                                                f"{name}++;", f"{name} = 4;", f"g(&{name});", f"p[{name}] = 1;", f"o.{name} = 1;",
                                                f"x = a->{name};", f"{name} += 1;", f"y = a & {name};", f"y = a && {name};"]))
        if rng.random() < .1:
            decls.append(f"    register {ty} {name}z = {lit};")
        if rng.random() < .1:
            body.append("    { " + f"{ty} {name} = 5; p[3] = {name}; " + "}")
    if rng.random() < .1:
        decls.insert(0, "    volatile int v;")
    if rng.random() < .2:
        decls.append("    #if 1")
    src = "void f(s32 *p, void *a) {\n" + "\n".join(decls) + "\n\n    id = g(a);\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["f"] * 12 + ["h"])]


FUNCTIONS = {"constant_local_restore.variants": variants}
