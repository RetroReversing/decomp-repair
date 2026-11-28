"""Generators for unsigned_float_bias: a three-component u32->f32 conversion loop, the target's ldc1 pool row and conversion
assembly, and a stand-in for the ROM reader (`read_data`): the wire carries `(has_reader, data_symbol, data)`."""
import struct

from . import common

CONV = ("cvt.d.w $f4, $f4\nbltzl $t0, .L1\nadd.d $f4, $f4, $f2\n{mid}cvt.s.d $f4, $f4")
MID = ["", "addiu $t1, $t1, 4\n", "lw $t2, 0($a0)\nnop\n", "jal foo\n", "sll $t1, $t1, 2\naddu $t1, $t1, $a0\n"]


def full(rng):
    ws = rng.choice(["w", "word", "temp"])
    head = rng.choice(["    ", "\t", ""]) + "idx = start; do { do {\n        u32 " + ws + " = src[idx + n];\n        "
    comps = []
    for i in range(3):
        idx = i if rng.random() < .93 else rng.choice([0, 1, 2])
        w = ws if rng.random() < .95 else "z"
        d = "dst" if rng.random() < .95 else "dst2"
        sh = rng.choice([">>", "<<"])
        op = rng.choice(["*", "&"])
        comps.append(f"{d}[{idx}] = (f32)((f64)(({w} {sh} {8 * i + 1}) {op} {rng.choice(['0xFF', '255', '3'])}U));"
                     + rng.choice(["\n        ", " ", "\n", " /* c */ ", ""]))
    body = head + "".join(comps) + "\n    } while (0); } while (n);\n"
    if rng.random() < .5:
        body = "s32 idx;\n" + body
    return "void conv(f32 *dst, u32 *src, s32 n) {\n" + body + "}\n"


def perfect(rng):
    ws = rng.choice(["w", "word", "temp"])
    comps = "".join(f"dst[{i}] = (f32)((f64)(({ws} {rng.choice(['>>', '<<'])} {8 * i + 1}) {rng.choice(['*', '&'])} {rng.choice(['0xFF', '255'])}U));"
                    + rng.choice(["\n        ", " ", "\n"]) for i in range(3))
    return ("void conv(f32 *dst, u32 *src, s32 n) {\n    idx = start; do { do {\n        u32 " + ws + " = src[idx + n];\n        "
            + comps + "\n    } while (0); } while (n);\n}\n")


def args(rng):
    if rng.random() < .6:
        sym = "D_80001234"
        rows = [["+", f"ldc1 $f2, %lo({sym})($at)", "?local"]] + [[" ", ln, ln] for _ in range(3) for ln in
                (CONV.replace("{mid}", rng.choice(MID)).replace("$f4", "$f4").split("\n"))]
        return [perfect(rng), "conv", rng.choice(["", "", "#define w 1\n"]), rows, True, sym, struct.pack(">d", 4294967296.0), True]
    src = full(rng) if rng.random() < .93 else common.c_text(rng, 8)
    name = rng.choice(["conv", "conv", "conv", "other"])
    reg = rng.choice(["$f4", "$f4", "$f6"])
    sym = rng.choice(["D_80001234", "D_80001240"])
    rows = []
    if rng.random() < .9:
        rows.append([rng.choice(["-", "+", "*"]), f"ldc1 {rng.choice(['$f2', '$f2', '$f0'])}, %lo({sym})($at)", rng.choice(["ldc1 $f2, %lo(?local)($at)", "?local", "x"])])
    if rng.random() < .1:
        rows.append([" ", f"ldc1 $f2, %lo({sym})($at)", "?local"])
    n = 3 if rng.random() < .85 else rng.choice([2, 4])
    asm = "\n".join(CONV.replace("$f4", reg).replace("{mid}", rng.choice(MID)) for _ in range(n))
    for line in asm.split("\n"):
        rows.append([" ", line, rng.choice(["", line])])
    rng.shuffle(rows) if rng.random() < .1 else None
    big = rng.random() < .7
    good = struct.pack(">d" if big else "<d", 4294967296.0)
    data = good if rng.random() < .9 else bytes(8)
    header = rng.choice(["", "", "extern const f64 D_80001234;\n", "#define w 1\n", "#define u32 unsigned\n"])
    return [src, name, header, rows, rng.random() < .95, sym if rng.random() < .93 else "D_other", data, big]


def python(source, name, header, rows, has_reader, data_symbol, data, big_endian):
    from decomprepair import unsigned_float_bias as m
    reader = (lambda sym, n: data if sym == data_symbol else b"") if has_reader else None
    return m.variants(source, name, header, [tuple(r) for r in rows], reader, big_endian)


args.python = python
FUNCTIONS = {"unsigned_float_bias.variants": args}
