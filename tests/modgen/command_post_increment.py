"""Generators for command_post_increment: `cmd = list; list += 8;` through a byte pointer global."""
from . import common

GLOBALS = ["gList", "gGfx", "D_80001000", "cur"]
LOCALS = ["cmd", "temp_v0", "p"]
PTRS = ["void *", "u8 *", "s8 *", "char *", "unsigned char *", "signed char *", "void*", "s32 *", "extern void *", "extern u8 *"]


def stmt(rng, locals_, g):
    t, r = rng.choice(locals_), g
    k = rng.random()
    if k < .35:
        return f"    {t} = {r};\n    {r} += {rng.choice(['8', '0x8', '8', '4', '0x10'])};"
    if k < .55:
        return f"    {t} = {r}; {r} = {t} + {rng.choice(['8', '0x8', '1'])};"
    if k < .65:
        return f"    {t} = {r};\n    {rng.choice(GLOBALS)} += 8;"
    if k < .75:
        return f"    {t} = {r}\n    ;{r} += 8;"
    if k < .85:
        return f"    x.{t} = {r};\n    {r} += 8;"
    return "    " + common.c_text(rng, 4)


def source(rng):
    g = rng.choice(GLOBALS)
    out = ["void f(void) {"]
    for _ in range(rng.randint(1, 4)):
        out.append(stmt(rng, LOCALS, g if rng.random() < .8 else rng.choice(GLOBALS)))
    out.append("}")
    return "\n".join(out)


def decls(rng):
    out = []
    for g in GLOBALS:
        if rng.random() < .6:
            out.append(f"{rng.choice(PTRS)}{rng.choice(['', ' '])}{g}{rng.choice([';', ' ;', ';'])}".replace("extern extern", "extern"))
    if rng.random() < .1:
        out.append("typedef struct { unsigned int w0; unsigned int w1; } M2CCommandPair;")
    if rng.random() < .1:
        out.append("// void *gList;")
    return "\n".join(out)


def variants(rng):
    src = source(rng)
    d = decls(rng)
    where = rng.random()
    if where < .45:
        return [d + "\n" + src, "f", ""]
    if where < .9:
        return [src, "f", d]
    return [d + "\n" + src + "\nvoid g(void){}", rng.choice(["f", "g", "q"]), d]


FUNCTIONS = {"command_post_increment.variants": variants}
