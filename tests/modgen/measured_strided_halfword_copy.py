"""Generators for measured_strided_halfword_copy (tests/module_diff.py): the two-dimensional halfword copy draft (`void f(u16 *arg)`, a `u16 *callee()`
prototype) and the target rows with the halfword load/store pair, the strides, the `lh` height/width reads and the call."""
from .wave3_m_common import NAME


def num(rng, n):
    return rng.choice([str(n), hex(n)])


def args(rng):
    row, col, dst, srcv, arg, callee, glob, label = rng.choice([("row", "col", "dst", "src", "arg", "getBuf", "gDim", "loop"), ("i", "j", "d", "s", "p", "alloc", "g", "L")])
    if rng.random() < .05:
        col = row
    h, w = rng.choice([(0x10, 0x12), (4, 6)])
    hs, ws = num(rng, h), num(rng, w)
    skip = rng.choice([8, 16, 32, 6, 0, 40000, 7])
    src = (f"u16 *{callee}(void *);\nextern void *{glob};\n\nvoid {NAME}(u16 *{arg}) {{\n    s32 {row};\n    s32 {col};\n    char *{dst};\n    char *{srcv};\n"
           f"    {srcv} = {arg};\n    {dst} = {callee}({glob});\n    {row} = 0;\n    if (M2C_FIELD({glob}, s16 *, {hs}) > 0) {{\n        do {{\n            {col} = 0;\n"
           f"            if (M2C_FIELD({glob}, s16 *, {ws}) > 0) {{\n                {label}: {{\n                    *(u16 *){dst} = *(u16 *){srcv};\n"
           f"                    {srcv} += 4;\n                    {col} += 1;\n                    {dst} += 2;\n                }}\n"
           f"                if ({col} < M2C_FIELD({glob}, s16 *, {ws})) goto {label};\n            }}\n            {row} += 1;\n"
           f"            {srcv} += {num(rng, skip)};\n        }} while ({row} < M2C_FIELD({glob}, s16 *, {hs}));\n    }}\n}}" + rng.choice([""] * 9 + ["\n"]))
    r = rng.random()
    if r < .05:
        src = src.replace("    s32", "    /* c */ s32", 1)
    elif r < .08:
        src = src.replace(f"u16 *{callee}(void *);\n", "")
    left = ["lhu $v0, ($s0)", "sh $v0, ($a1)", "addiu $s0, $s0, 4", "addiu $a1, $a1, 2", f"addiu $s0, $s0, {rng.choice([skip, hex(skip)])}",
            f"lh $v1, {h}($s2)", f"lh $v1, {rng.choice([w, hex(w)])}($s2)", f"jal {callee}", f"lui $a0, %hi({glob})", "nop"]
    if rng.random() < .1:
        left.pop(rng.randrange(len(left)))
    if rng.random() < .05:
        left[0] = "lhu $v0, 2($s0)"
    rows = [[rng.choice([" ", "<", ">"]), l, l] for l in left]
    hdr = rng.choice([""] * 12 + [f"#define {rng.choice([row, callee, glob])} 1\n"])
    if rng.random() < .1:
        hdr = f"u16 *{callee}(void *);\n"
    return [src, NAME if rng.random() < .97 else "g", hdr, rows]


FUNCTIONS = {"measured_strided_halfword_copy.variants": args}
