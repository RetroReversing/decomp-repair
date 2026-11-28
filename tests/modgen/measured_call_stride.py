"""Generators for measured_call_stride (tests/module_diff.py): a guarded float store then two calls, and the measured rows with the swapped a0/v0 registers."""
import re

TARGET = ["sll $a0, $a1, 1", "lui $at, %hi({i})", "lwc1 $f4, %lo({i})($at)", "lui $at, 0x3F80", "mtc1 $at, $f6", "nop",
          "mul.s $f8, $f4, $f6", "lui $v0, %hi({b})", "lw $v0, %lo({b})($v0)", "addu $a0, $a0, $a1", "sll $a0, $a0, 2",
          "lui $at, %hi({o})", "swc1 $f8, %lo({o})($at)", "jal {c}", "addu $a0, $v0, $a0"]
CHANGED = [0, 7, 8, 9, 10, 14]


def swap(t):
    return re.sub(r"\$(?:a0|v0)\b", lambda m: {"$a0": "$v0", "$v0": "$a0"}[m[0]], t)


def args(rng):
    c1, c2 = rng.choice([("func_1", "func_2"), ("func_1", "func_1"), ("callA", "callB")])
    ind = rng.choice(["    ", "        "])
    kind = rng.choice(["s32"] * 9 + ["u8"])
    ik = rng.choice(["u8"] * 9 + ["s8"])
    idx = f"M2C_FIELD(&D_20, {ik} *, {rng.choice(['1', '0x4'])})"
    scale = f"M2C_FIELD(&D_10, {kind} *, 0) + ({idx} * {rng.choice(['12', '12', '0xC', '8', '12u'])})"
    later = scale if rng.random() < .9 else scale.replace("D_10", "D_11")
    rhs = rng.choice(["M2C_FIELD(&D_1, f32 *, 4) * 1.5f"] * 4 + ["(f32) (M2C_FIELD(&D_1, f32 *, 4) * 2.0f)"] * 4 + ["3"])
    cond = idx if rng.random() < .85 else "c != 0"
    pre = ""
    src = (f"void f(s32 c) {{\n    s32 x;\n    if ({cond}) {{\n{pre}{ind}M2C_FIELD(&D_5, f32 *, 8) = {rhs};\n"
           f"{ind}{c1}({scale}, {idx});\n{ind}{c2}({later}, {idx});\n    }}\n}}\n")
    if rng.random() < .08:
        src = src.replace("M2C_FIELD", "M2C_FELD")
    header = rng.choice(["", "", "", "int __repair_stride_x;\n"])
    t = [x.format(i="D_1", b="D_2", o="D_3", c=c1) for x in TARGET]
    cand = list(t)
    for i in CHANGED[:-1]:
        cand[i] = swap(t[i])
    cand[14] = "addu $a0, $a0, $v0"
    rows = [["x", "beqz $a1, .L1", "beqz $a1, .L1"]]
    pre_rows = [["x", "lbu $a1, " + rng.choice(["0x0($s0)", "0($s3)", "($s7)", "4($s0)"]), "nop"]]
    kinds = ["r" if i in CHANGED else "x" for i in range(15)]
    if rng.random() < .05:
        kinds[3] = "r"
    body = [[kinds[i], t[i], cand[i]] for i in range(15)]
    if rng.random() < .07:
        body[8][2] = "nop"
    tail = [["x", "jal " + c2, "jal " + c2]] + ([["x", "jal " + c1, "nop"]] if rng.random() < .1 else [])
    first_row = rng.choice([rows, [["x", "nop", "nop"]], rows])
    allrows = (pre_rows if rng.random() < .93 else []) + first_row + body + tail
    first = len(allrows) - len(body) - len(tail)
    changed = [first + c for c in CHANGED]
    if rng.random() < .05:
        changed = changed[:5]
    if rng.random() < .05:
        changed[2] += 1
    if rng.random() < .04:
        allrows = allrows[:first + 10]
    return [src, rng.choice(["f"] * 9 + ["g"]), header, allrows, changed]


FUNCTIONS = {"measured_call_stride.variants": args}
