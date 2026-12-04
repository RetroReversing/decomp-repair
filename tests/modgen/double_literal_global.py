"""Generators for double_literal_global (tests/module_diff.py): double globals read in a function and loaded with `ldc1` (or `li.d`) in its asm."""

WORDS = [0x3FE0000000000000, 0x3FF0000000000000, 0x4009000000000000, 0xC000000000000000, 0x3FB999999999999A, 0x400921FB54442D18, 0x4059000000000000,
         0x3F50624DD2F1A9FC, 0x43E0000000000000, 0x7FF0000000000000, 0x0000000000000001, 0x8000000000000000, 0x3FD5555555555555, 0x40C3880000000000,
         0x3BF0000000000000, 0x4330000000000000, 0xBFE0000000000000, 0x41D0000000000000, 0x12345678]
SYMS = ["D_800D2EF0", "D_800D2F00", "gHalf", "D_00001234", "dbl_x", "D_800AB000"]
SYMS = SYMS + ["D_800D3%03X" % i for i in range(10)]


def args(rng):
    syms = rng.sample(SYMS, rng.choice([1, 2, 3] * 8 + [9, 10, 12, 14]))
    words = {s: rng.choice(WORDS[:7] + WORDS) if rng.random() < .95 else rng.choice([-5, 2 ** 70, rng.getrandbits(64), 0]) for s in syms}
    decls, body, asm = [], [], []
    for s in syms:
        ty = rng.choice(["f64"] * 12 + ["double"] * 4 + ["f32", "s32", "f64 *", "volatile f64", "M2C_UNK"])
        if rng.random() < .93:
            decls.append(rng.choice([f"extern {ty} {s};"] * 5 + [f"{ty} {s};", f"static {ty} {s} = 1.0;", f"extern {ty} {s}[2];", f"extern {ty} *{s};"]))
        for _ in range(rng.randint(1, 3)):
            body.append(rng.choice([f"  x = (f64) y + {s};", f"  if (a > {s}) {{ y = 1; }}", f"  x = {s} * {s};", f"  x = y - {s};", f"  z = g({s});"] * 4
                                   + [f"  {s} = 2.0;", f"  p = &{s};", f"  y = {s}[1];", f"  x += {s}++;", f"  x = o->{s};"]))
        for _ in range(rng.randint(1, 2)):
            k = rng.random()
            if k < .75:
                asm.append(f"lui $at, %hi({s})")
                asm.append(f"ldc1 $f4, %lo({s})($at)")
            elif k < .88:
                asm.append(f"lui $at, %hi({s})")
                asm.append(f"lw $s4, %lo({s})($at)")
                asm.append(f"lw $s5, %lo({s}+4)($at)")
            elif k < .92:
                asm.append(f"/* 12 */ ldc1 $f4, %lo({s})($at) /* c */")
            elif k < .95:
                asm.append(f"glabel {s}")
                asm.append(f"lw $v0, %lo({s})($at)")
            elif k < .975:
                asm.append(f"lui $s4, %hi({s})")
                asm.append(f"lw $s4, %lo({s})($s4)")
            else:
                asm.append(f"sdc1 $f4, %lo({s})($at)")
    src = "\n".join(decls) + "\ns32 fn(s32 a) {\n  f64 x;\n  f64 y;\n  f64 z;\n" + "\n".join(body) + "\n  return 0;\n}\n"
    if rng.random() < .2:
        src += "void other(void) {\n  x = " + rng.choice(syms) + ";\n}\n"
    header = ""
    if rng.random() < .2:
        header = "\n".join(d for d in decls if rng.random() < .8)
    wd = dict(words)
    if rng.random() < .05:
        wd = {}
    return [src, rng.choice(["fn"] * 20 + ["other"]), header, "\n".join(asm) if rng.random() < .95 else "", wd if wd else rng.choice([wd, None])]


FUNCTIONS = {"double_literal_global.variants": args}
