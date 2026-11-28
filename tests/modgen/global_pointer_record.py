"""Generators for global_pointer_record (tests/module_diff.py): extern pointer/scalar globals, stores through them, `L = &G;` address locals."""
from . import common

GLOBALS = ["gBlock", "gVoice", "D_80001000", "gCount", "gp"]


def store(rng, g):
    k = rng.random()
    off = rng.choice(["0x34", "8", "0x10", "4"])
    if k < .55:
        return f"    *(f32 *)((char *)({g}) + {off}) = {rng.choice(['0.0f', 'x', 'y * 2'])};"
    if k < .7:
        return f"    *(s32 *)((char *){g} + {off}) = 1;"
    if k < .8:
        return f"    M2C_FIELD({g}, f32 *, {off}) = 1.0f;"
    if k < .85:
        return f"    *(s32 *)((char *)({g}) + {off}) == 1;"
    return f"    {g} = alloc();"


def source(rng):
    out = []
    gs = rng.sample(GLOBALS, rng.randint(1, 3))
    for g in gs:
        k = rng.random()
        if k < .7:
            out.append(f"extern {rng.choice(['void', 'Block', 'const Block', 'struct S'])} *{g};")
        elif k < .8:
            out.append(f"extern {rng.choice(['s32', 'unsigned int', 'signed char', 'struct', 'f32'])} {g};")
        else:
            out.append(rng.choice([f"extern void * {g};", f"extern void *{g}; // c", f" extern void *{g};"]))
    body = []
    for _ in range(rng.randint(2, 9)):
        g = rng.choice(gs)
        k = rng.random()
        if k < .55:
            body.append(store(rng, g))
        elif k < .65:
            body.append(rng.choice([f"    {g} += 1;", f"    {g}++;", f"    --{g};", f"    {g} = {g} + 1;", f"    {g} = ({g});", f"    x = {g};"]))
        elif k < .72:
            body.append(rng.choice([f"    p = &{g};", f"    x = a.{g};", f"    x = b->{g};", f"    y = {g}.block;"]))
        elif k < .75:
            body.append(rng.choice(["    a->x = 1;", "    arr[i] = 2;", "    *(s32 *)(p + 4) = 1;", "    q->f = r->g;", "    F(1) = 2;"]))
        elif k < .85:
            loc = rng.choice(["base", "pp"])
            body.append(rng.choice([f"    {loc} = &{g};", f"  {loc} = & {g};", f"    x = (*{loc});", f"    ((*{loc}));", f"    z = (*{loc}) + 1;"]))
        else:
            body.append("    " + common.c_text(rng, 4))
    decls = [rng.choice(["    void **base;", "    Block **pp;", "    const T * *base;", "    int *base;"]) for _ in range(rng.randint(0, 2))]
    head = "void func_80001234(void) {\n"
    return "\n".join(out) + "\n" + head + "\n".join(decls + body) + "\n}\n"


def args(rng):
    src = source(rng)
    header = rng.choice(["", "", "", "extern void *gBlock;", "int gCount;", "/* gVoice */"])
    return [src, "func_80001234", header]


FUNCTIONS = {"global_pointer_record.variants": args}
