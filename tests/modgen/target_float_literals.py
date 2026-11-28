"""Generators for target_float_literals (tests/module_diff.py): trig setups with double literals and a target that builds single-precision words."""
import struct

WORDS = [0x42340000, 0x40800000, 0x40490FDB, 0x43340000, 0x3F800000, 0x41200000, 0x3727C5AC, 0x4E6E6B28, 0x3DCCCCCD, 0x40000000, 0x34000000, 0x43480000]
LITS = ["45", "4.0", "3.14", "180.0", "180", "3.1415927f", "1.0f", "2.5", "100.0", "5.0", "45", "4.0", "3.14", "180.0", "3.1415927f", "3.141", "1.0f", "10", "2", "1e-5", "0.1", "100.0", "5e8", "45.", ".5", "1000000000", "0.0001", "20", "180", "3.0e1"]


def fmt(v, rng):
    kind = rng.random()
    if kind < .3:
        return repr(v)
    if kind < .5:
        return str(int(v)) if v == int(v) else f"{v:.2f}"
    if kind < .7:
        return f"{v * (1 + rng.choice([0, 0.0005, -0.0015, 0.01])):.5g}"
    return f"{v:.3f}"


def asm(rng, words):
    out = []
    for w in words:
        reg = rng.choice(["$at", "$v0", "$t0"])
        style = rng.random()
        if style < .4:
            out.append(f"    lui {reg}, (0x{w:08X} >> 16)")
            if w & 0xFFFF:
                out.append(f"    ori {reg}, {reg}, (0x{w:08X} & 0xFFFF)")
        elif style < .7:
            out.append(f"    lui {reg}, 0x{w >> 16:X}")
            if w & 0xFFFF and rng.random() < .8:
                out.append(f"    ori {reg}, {reg}, 0x{w & 0xFFFF:X}")
        elif style < .8:
            out.append(f"    lui {reg}, {w >> 16}")
        else:
            out.append(f"    /* 1234 */ lui {reg}, (0x{w:08X} >> 16) /* c */")
        for _ in range(rng.choice([0, 0, 1, 2, 3])):
            out.append(rng.choice(["    addu $a0, $a0, $a1", "    sll $a0, $a0, 2", "  "]))
        out.append(rng.choice([f"    mtc1 {reg}, $f2", f"    mtc1 {reg}, $f2", "    mtc1 $zero, $f4", f"    mtc1 {reg},$f6"]))
    out.append(rng.choice(["    mul.s $f0, $f0, $f2", "    add.s $f0, $f0, $f4", "    c.lt.s $f0, $f2", "    mul.s $f0, $f0, $f2", "    mul.d $f0, $f0, $f2", "    div.s $f12, $f12, $f20"]))
    if rng.random() < .03:
        out.insert(0, rng.choice(["    lui $at, 010", "    lui $at, 0x1FFFFFFFF", "    lui $at, (0x1FFFFFFFFF >> 16)"]))
        out.insert(1, "    mtc1 $at, $f2")
    rng.shuffle(out) if rng.random() < .05 else None
    return rng.choice(["\n", "\r\n", "\n\n"]).join(out) + rng.choice(["", "\n"])


def args(rng):
    words = rng.sample(WORDS, rng.randint(1, 4))
    lits = LITS + [fmt(struct.unpack(">f", struct.pack(">I", w))[0], rng) for w in words for _ in range(3)]
    stmts = []
    for _ in range(rng.randint(1, 6)):
        a, b = rng.choice(lits), rng.choice(lits)
        stmts.append("    " + rng.choice([
            f"D_1[i] = i * {a};", f"D_1[i] = D_1[i] + {a};", f"D_1[i] = __sinf((f32)(D_1[i] * {a} / {b}));", f"x = y / {a};", f"x = {a} * y;",
            f"D_1[{a}] = 1;", f"x = D_1[i * {a}];", f"x = (y + 1) * {a};", f"x = f({a}, {b});", f"x = y * {a}f;", f"y = z{a};"]))
    pre = rng.choice(["", "#if 1\n"]) if rng.random() < .05 else ""
    src = f"{pre}extern f32 D_1[8];\nvoid func_1(void)\n{{\n    s32 i;\n" + "\n".join(stmts) + "\n}\n"
    return [src, rng.choice(["func_1"] * 15 + ["x"]), asm(rng, words) if rng.random() < .95 else ""]


FUNCTIONS = {"target_float_literals.variants": args}
