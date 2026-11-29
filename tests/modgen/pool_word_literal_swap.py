"""Generators for pool_word_literal_swap (tests/module_diff.py): float literals in a function that the target loads as named pool words."""
import struct

VALUES = ["500.0f", "-150.0f", "1e3f", "0.5f", "2.f", ".25f", "3.14159f", "1.0f", "100.0f", "1e40f", "0.0f", "-0.5f", "7f"]
SYMS = ["D_8000930C", "D_80009310", "gPool", "D_80009314", "flt_x"]


def bits(text):
    v = float(text.rstrip("fF"))
    try:
        return struct.unpack(">I", struct.pack(">f", v))[0]
    except OverflowError:
        return 0x7F800000


def source(rng, lits):
    body = []
    for lit in lits:
        for _ in range(rng.randint(1, 3)):
            body.append(rng.choice([f"  x = y * {lit};", f"  if (a > {lit}) {{ y = 1; }}", f"  x = a -{lit};", f"  x = a - {lit};", f"  x = ({lit}) + {lit};",
                                    f"  y = x{lit};", f"  x = f({lit});", f"  y = x[{lit}];"]))
    pre = rng.choice(["", "", "  volatile int v;\n", "  asm(\"nop\");\n"])
    return "s32 fn(f32 a) {\n  f32 x;\n  f32 y;\n" + pre + "\n".join(body) + "\n  return 0;\n}\n"


def args(rng):
    syms = rng.sample(SYMS, rng.randint(1, 3))
    lits = [rng.choice(VALUES) for _ in syms]
    words = {s: (bits(l) if rng.random() < .85 else rng.choice([0x12345678, -1, 0x3F800000])) for s, l in zip(syms, lits)}
    src = source(rng, lits)
    decls = []
    for s in syms:
        if rng.random() < .35:
            decls.append(rng.choice([f"extern f32 {s};", f"extern const f32 {s};", f"extern f64 {s};", f"f32 {s}[2];", f"extern s32 {s};", f"extern f32 *{s};", f"static f32 {s} = 1.0f;"]))
    header = ""
    if decls and rng.random() < .4:
        header, decls = "\n".join(decls), []
    src = "\n".join(decls) + ("\n" if decls else "") + src
    asm = []
    for s in syms:
        k = rng.random()
        if k < .6:
            asm += [f"lui $at, %hi({s})", f"lwc1 $f4, %lo({s})($at)"]
        elif k < .7:
            asm.append(f"lwc1 $f4, %gp_rel({s})($gp)")
        elif k < .8:
            asm.append(f"lw $v0, %lo({s})($at)")
    words_arg = words if rng.random() < .93 else rng.choice([{}, None])
    return [src, rng.choice(["fn"] * 19 + ["other"]), header, "\n".join(asm) if rng.random() < .95 else "", words_arg]


FUNCTIONS = {"pool_word_literal_swap.variants": args}
