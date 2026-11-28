"""Generators for float_triple_struct_copy (tests/module_diff.py): runs of three f32 member copies in each cell spelling
(raw offset casts, M2C_FIELD, `local.spNN` frame members, array elements), with broken runs, other statements and typedefs."""
import random

BASES = ["arg0", "arg1", "obj", "p"]
FRAMES = ["local", "hit", "sp"]


def raw(rng, base, off):
    if rng.random() < .5:
        return f"*(f32 *)((char *){base} + 0x{off:X})" if off or rng.random() < .5 else f"*(f32 *)((char *){base})"
    if rng.random() < .5:
        return f"M2C_FIELD({base}, f32 *, 0x{off:X})"
    return rng.choice([f"(*(f32 *)((u8 *)({base}) + {off}))", f"*(f32 *)((s8 *){base} + {off})", f"M2C_FIELD({base}, f32 *, {off})"])


def cells(rng, kind, base, start):
    if kind == "raw":
        return [raw(rng, base, start + 4 * k) for k in range(3)]
    if kind == "sp":
        return [f"{base}.sp{start + 0x40 + 4 * k:X}" for k in range(3)]
    return [f"{base}[{k}]" for k in range(3)]


def kind(rng):
    return rng.choice(["raw", "raw", "sp", "el"])


def run(rng, indent):
    lk, rk = kind(rng), kind(rng)
    lb = rng.choice(BASES if lk == "raw" else FRAMES + ["hit50"])
    rb = rng.choice(BASES if rk == "raw" else FRAMES + ["v"])
    if rng.random() < .15:
        rb = lb
        rk = lk
    lo, ro = rng.choice([0, 0x10, 0x24]), rng.choice([0, 0x10, 0x24, 0x30])
    left, right = cells(rng, lk, lb, lo), cells(rng, rk, rb, ro)
    if rng.random() < .1:
        right[1] = right[1].replace("4", "8", 1)
    cast = rng.choice(["", "", "(f32) "])
    return [f"{indent}{l} = {cast}{r};" for l, r in zip(left, right)]


def variants(rng):
    indent = rng.choice(["    ", "  ", "\t", ""])
    lines = []
    if rng.random() < .8:
        lines.append(rng.choice(["void func_80001234(void *arg0, void *arg1) {", "s32 func_80001234(void *arg0) {", "void other(void) {"]))
    for _ in range(rng.randint(1, 4)):
        if rng.random() < .3:
            lines.append(indent + rng.choice(["temp = 1;", "foo(arg0);", "x = y + 1;", "arg0->a = 3;"]))
        lines += run(rng, indent)
        if rng.random() < .1:
            lines.pop()
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), indent + "x = 0x010;")
    if rng.random() < .05:
        lines.append(indent + "*(f32 *)((char *)arg0 + 010) = arg1[0];")
    lines.append("}")
    src = "\n".join(lines) + rng.choice(["", "\n"])
    if rng.random() < .15:
        src = "typedef struct { f32 x, y, z; } F32x3;\n" + src
    return [src, rng.choice(["func_80001234", "func_80001234", "", "nothere"])]


FUNCTIONS = {"float_triple_struct_copy.variants": variants}
