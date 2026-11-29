"""Generators for statement_slide (tests/module_diff.py): straight-line runs of simple statements over M2C_FIELD cells, locals and globals."""
from . import common

HEADER = "typedef struct Emitter { u8 kind; u8 pad; u16 flags; struct Emitter *owner; s32 count; u8 bytes[4]; } Emitter;\n"


def stmt(rng, record):
    k = rng.random()
    off = rng.choice(["0x4A", "0x4B", "0x50", "4", "0", "0x10", "2"])
    ty = rng.choice(["u8", "u16", "s32", "u32", "s8"])
    if k < .15:
        return f"M2C_FIELD(p, {ty} *, {off}) = {rng.choice(['1', '0x10', 'a', 'x + 1'])};"
    if k < .25:
        return f"{rng.choice(['x', 'y'])} = M2C_FIELD(p, {ty} *, {off});"
    if k < .33:
        return f"*(({ty} *) (((char *) p) + {off})) = {rng.choice(['2', 'x'])};"
    if k < .4:
        return f"(*({ty} *)((char *)(p) + {off})) = {rng.choice(['2', 'y'])};"
    if k < .5:
        return rng.choice(["x = 1;", "y = x + 2;", "flags |= 0x80800;", "x += 3;", "y = a * 2;", "z = x;", "flags = 0;"])
    if k < .58:
        return rng.choice(["phase += 0.21f;", "height = 120.0f;", "phase = height + 1.5f;", "height = phase;"])
    if k < .66:
        return rng.choice(["f(x);", "g();", "x = h(y);", "y = __cosf(phase);"])
    if k < .74:
        return rng.choice([f"M2C_FIELD(&D_8007FC64, u8 *, {rng.choice([0, 1, 2])}) = 3;", "D_8007FC64 = 1;", "D_8007FC65 = 2;", "*((u16 *) (&D_8007FC64)) = 1;", "G = x;"])
    if k < .8:
        return rng.choice(["rec[3] = 1;", "q->field = 2;", "*r = 3;", "x = rec[1];", "kind = 0;"])
    if record and k < .95:
        return rng.choice(["((Emitter *) arg0)->owner = ((Emitter *) arg0)->owner;", "((Emitter *) arg0)->kind = 1;", "((Emitter *)(arg0))->flags = 2;",
                           "x = ((Emitter *) arg0)->count;", "((Emitter *) arg0)->bytes[1] = 3;", "((Emitter *) arg0)->count = 4;", "((Emitter *) arg1)->pad = 5;"])
    return rng.choice(["x = y;", "y = x;", "a = a;", "x &= 0xFF;"])


def source(rng, name):
    record = rng.random() < .35
    params = "u8 *p, s32 a" if not record else "Emitter *arg0, s32 a, Emitter *arg1"
    decls = "".join(f"    {t} {v};\n" for t, v in [("s32", "x"), ("s32", "y"), ("s32", "z"), ("u32", "flags"), ("f32", "phase"), ("f32", "height")] if rng.random() < .85)
    if rng.random() < .1:
        decls += "    s32 w;\n    s32 *wp = &w;\n"
    runs = []
    for _ in range(rng.randint(1, 2)):
        runs.append("\n".join("    " + stmt(rng, record) for _ in range(rng.randint(2, 7))))
    sep = rng.choice(["\n    if (a) {\n    }\n", "\n", "\n    while (a) {\n        a--;\n    }\n"])
    body = sep.join(runs)
    if rng.random() < .1:
        body += "\n    return;"
    return f"void {name}({params}) {{\n{decls}{body}\n}}\n"


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    hdr = HEADER if rng.random() < .9 else ""
    return [source(rng, name if rng.random() < .96 else "other"), name, hdr]


FUNCTIONS = {"statement_slide.variants": args}
