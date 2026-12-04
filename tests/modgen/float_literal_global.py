"""Generators for float_literal_global (tests/module_diff.py): float globals read in a function and loaded as `lwc1` in its asm."""
import random
import struct

WORDS = [0x3F800000, 0x40490FDB, 0xC1200000, 0x3DCCCCCD, 0x42C80000, 0x358637BD, 0x7F800000, 0x00000001, 0x80000000,
         0x44800000, 0x3F000000, 0x4B000000, 0x2F800000, 0x4F800000, 0xBF800000, 0x41A00000, 0x3E99999A, 0x80008274, 0x12345678, 0x5F3759DF]
SYMS = ["D_80001000", "D_80008274", "gScale", "D_00001234", "flt_x", "D_800AB000"]
SYMS = SYMS + ["D_8000A%03X" % i for i in range(10)]


def args(rng):
    syms = rng.sample(SYMS, rng.choice([1, 2, 3] * 8 + [9, 10, 12, 14]))
    words = {s: rng.choice(WORDS) if rng.random() < .85 else rng.choice([-5, 2 ** 33, rng.getrandbits(32)]) for s in syms}
    decls, body, asm = [], [], []
    for s in syms:
        ty = rng.choice(["f32", "f32", "f32", "float", "s32", "u32", "M2C_UNK", "f64", "volatile f32", "f32 *"])
        if rng.random() < .85:
            decls.append(rng.choice([f"extern {ty} {s};", f"{ty} {s};", f"static {ty} {s} = 1.0f;"]))
        n = rng.randint(1, 3)
        for _ in range(n):
            body.append(rng.choice([f"  x = y * {s};", f"  if (a > {s}) {{ y = 1; }}", f"  x = {s} + {s};", f"  {s} = 2.0f;",
                                    f"  p = &{s};", f"  y = {s}[1];", f"  x += {s}++;"]))
        if rng.random() < .5 and s.startswith("D_"):
            addr = s[2:]
            body.append(rng.choice([f"  x = *(f32 *)0x{addr};", f"  k = *(f32 *)0x{addr};\n  if (k > o->x) {{ y = k; }}\n  if (a < k) {{ y = 0; }}",
                                    f"  *(f32 *)0x{addr} = x;", f"  x = *(float *)(0x{addr}) + 1;", f"  x = *(f32 *)0x{addr}U;"]))
        for _ in range(rng.randint(1, 2)):
            k = rng.random()
            if k < .6:
                asm.append(f"lui $at, %hi({s})")
                asm.append(f"lwc1 $f4, %lo({s})($at)")
            elif k < .75:
                asm.append(f"lwc1 $f4, %gp_rel({s})($gp)")
            elif k < .85:
                asm.append(f"lw $v0, %lo({s})($at)")
            elif k < .9:
                asm.append(f"lwc1 $f4, %lo({s}+4)($at)  /* c */")
            else:
                asm.append(f"swc1 $f4, %lo({s})($at)")
    src = "\n".join(decls) + "\ns32 fn(s32 a) {\n  f32 x;\n  f32 y;\n  f32 k;\n" + "\n".join(body) + "\n  return 0;\n}\n"
    if rng.random() < .2:
        src += "void other(void) {\n  x = " + rng.choice(syms) + ";\n}\n"
    header = ""
    if rng.random() < .2:
        header = "\n".join(d for d in decls if rng.random() < .8)
    if rng.random() < .15:
        src = src.replace("  f32 k;\n", "  f32 k;\n", 1)
    wd = dict(words)
    if rng.random() < .05:
        wd = {}
    return [src, rng.choice(["fn"] * 20 + ["other"]), header, "\n".join(asm) if rng.random() < .95 else "", wd if wd else rng.choice([wd, None])]


FUNCTIONS = {"float_literal_global.variants": args}
