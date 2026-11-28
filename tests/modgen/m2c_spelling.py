"""Generators for m2c_spelling (tests/module_diff.py): m2c drafts with the M2C_DEFINES block, M2C_FIELD uses and frame-slot defines."""
from . import common

FIELD_DEF = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"
FIELD_ODD = ["#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((u8 *)(expr) + (offset)))", "  #  define M2C_FIELD(expr,type_ptr,offset)   (*(type_ptr)((s8 *)(expr) + (offset)))  ",
             "#define M2C_FIELD(e, t, o) 0"]
TYPEDEFS = ["typedef s32 M2C_UNK;", "typedef s8 M2C_UNK8;", "typedef s16 M2C_UNK16;", "typedef s32 M2C_UNK32;", "typedef u8 M2C_UNK8;", "typedef s32  M2C_UNK16;", "  typedef s16 M2C_UNK16 ;"]
BASES = ["arg0", "&D_80001000", "p->q", "sp10", "(arg0 + 4)", "(*(s32 *)x)", "f(1, 2)", "a + b", "&x.y", "temp_v0", "arg0->next->prev", "-1", "(a)"]
TYPES = ["s32 *", "M2C_UNK *", "M2C_UNK8 *", "u16 *", "M2C_UNK32 **", "f32 *", "s16*", "struct Foo *"]
OFFS = ["0", "4", "0x10", "8 + 4", "(k)", "-4", "n", "0x1F", "(a, b)", "i * 2", "-0x8"]


def field(rng, depth=0):
    base = rng.choice(BASES)
    if depth < 2 and rng.random() < .25:
        base = field(rng, depth + 1)
    t = rng.choice(TYPES)
    off = rng.choice(OFFS)
    if rng.random() < .1:
        return rng.choice([f"M2C_FIELD({base}, {t})", f"M2C_FIELD({base}, {t}, {off}, 1)", f"XM2C_FIELD({base}, {t}, {off})", f"M2C_FIELD({base}, {t}, {off}"])
    return f"M2C_FIELD({base}, {t}, {off})"


def block(rng):
    lines = ["#ifndef M2C_DEFINES"]
    if rng.random() < .85:
        lines.append(FIELD_DEF if rng.random() < .8 else rng.choice(FIELD_ODD))
    lines += rng.sample(TYPEDEFS, rng.randint(0, 4))
    lines.append("#define M2C_ERROR(x) 0")
    lines.append("#endif")
    return "\n".join(lines) + rng.choice(["\n", "\n", ""])


def slots(rng):
    out = []
    names = ["sp30", "sp34", "sp38"]
    base = rng.choice(["locals", "frame"])
    for n in names[:rng.randint(1, 3)]:
        out.append(rng.choice([f"#define {n} {base}.{n}", f"#define {n} {base}.{n}", f"  #  define {n}\t{base}.m_{n}", f"#define {n} other.{n}", f"#define {n} {base}.{n} + 1"]))
    return names, base, out


def source(rng):
    out = []
    names, base, defs = slots(rng)
    if rng.random() < .8:
        out.append(block(rng))
    func = ["void func_80001000(s32 arg0) {"]
    if rng.random() < .8:
        func.append(rng.choice([f"    struct {{ s32 sp30; s32 sp34; s32 sp38; }} {base};", f"    struct Locals {base};", f"    }} {base};", "    s32 x;"]))
    for d in defs:
        if rng.random() < .8:
            func.append(d)
    for _ in range(rng.randint(0, 6)):
        k = rng.random()
        if k < .5:
            func.append("    " + rng.choice(["x = {};", "{} = y;", "f({});"]).format(field(rng)))
        elif k < .75:
            n = rng.choice(names)
            func.append("    " + rng.choice(["{} = 1;", "x = {} + 1;", "y.{};", "z->{};", "f({});", "{}_x = 2;", "M2C_UNK a;", "M2C_UNK8 b = 1;", "M2C_UNK32 c;", "M2C_UNK16 d;", "XM2C_UNK e;"]).format(n))
        elif k < .85:
            func.append(rng.choice(["#undef sp30", "#define sp30 5"]))
        else:
            func.append("    " + common.c_text(rng, 4))
    func.append("}")
    out.append("\n".join(func) + "\n")
    if rng.random() < .15:
        out.append("x = " + field(rng) + ";\n")
    return "\n".join(out)


def one(rng):
    return [source(rng)]


def variants(rng):
    return [source(rng), "func_80001000"]


FUNCTIONS = {"m2c_spelling.frame_slots": one, "m2c_spelling.plain": one, "m2c_spelling.variants": variants}
