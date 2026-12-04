"""Generators for extern_size_widen (tests/module_diff.py): small extern scalars read in a function and split by the target's asm."""
import random

TYPES = ["s32", "u32", "f32", "float", "s16", "u8", "s8", "u16", "int", "unsigned int", "unsigned  short", "char", "f64", "void *", "u8 *", "s64", "struct X"]
FLAGS = [["-G4", "-mips2", "-O2"], ["-G", "8", "-O2"], ["-G0"], ["-O2"], ["-G2"], ["-G8", "-G4"], [], "-G4 -mips2", "-G 16", ["-G", "x"], ["-G16"]]
SYMS = ["D_800B9ECC", "D_8000949C", "gCount", "D_1000", "sVal"]


def args(rng):
    syms = rng.sample(SYMS, rng.randint(1, 3))
    decls, body, asm = [], [], []
    for s in syms:
        ty = rng.choice(TYPES)
        if rng.random() < .93:
            decls.append(rng.choice([f"extern {ty} {s};", f"extern {ty} {s};", f"extern {ty}   {s} ;", f"  extern {ty} {s};", f"{ty} {s};"]))
        for _ in range(rng.randint(1, 2)):
            body.append(rng.choice([f"  x = y * {s};", f"  if (a > {s}) {{ y = 1; }}", f"  x = {s} + {s};", f"  {s} = 2;",
                                    f"  p = &{s};", f"  y = {s}[1];", f"  x += {s}++;", f"  x = (f32) {s} * a;"]))
        for _ in range(rng.randint(1, 3)):
            k = rng.random()
            reg = rng.choice(["v0", "v1", "at", "a0"])
            if k < .55:
                asm.append(f"lui $%s, %%hi({s})" % reg)
            elif k < .75:
                asm.append(f"lw $v1, %lo({s})($v0)")
            elif k < .82:
                asm.append(f"lw $a0, %gp_rel({s})($gp)")
            elif k < .9:
                asm.append(f"/* 8 80 */ lui $v0, %hi({s}+4)")
            else:
                asm.append(f"glabel {s}")
    src = "\n".join(decls) + "\ns32 fn(s32 a) {\n  f32 x;\n  f32 y;\n" + "\n".join(body) + "\n  return 0;\n}\n"
    if rng.random() < .2:
        src += "void other(void) {\n  x = " + rng.choice(syms) + ";\n}\n"
    header = ""
    if rng.random() < .15:
        header = "\n".join(d for d in decls if rng.random() < .8)
    return [src, rng.choice(["fn"] * 20 + ["other"]), header, "\n".join(asm) if rng.random() < .95 else "", rng.choice(FLAGS)]


FUNCTIONS = {"extern_size_widen.variants": args}
