"""Generators for measured_carried_loop_test (tests/module_diff.py): the m2c draft of a bounded loop with a synthetic first-iteration test
(`void f(void *obj)`), the target's and the candidate's instruction rows (marker, left, right), the M2C_FIELD macro in the source or not."""
from .wave3_m_common import NAME

DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8*)(expr) + (offset)))\n"
TARGET = ["and $s3, $v1, $v0", "move $s2, $a0", "sltiu $v0, $s0, 2", "bnez $v0, 1c", "move $a0, $s1", "beql $s3, $zero, 20",
          "addiu $s0, $s0, 1", "move $a0, $s1", "jal func_80001000"]
CANDIDATE = ["and $s3, $v1, $v0", "addiu $v1, $zero, 1", "move $s2, $a0", "bnez $v1, 20", "move $a0, $s1", "beql $s3, $zero, 20"]
IDS = ["flag", "mode", "carry", "index", "count", "src", "obj", "dst", "callee", "next", "L1", "x", "y"]


def number(rng):
    n = rng.choice([0, 3, 4, 8, 0x10, 0x24])
    return rng.choice([str(n), hex(n)])


def args(rng):
    ids = ["flag", "mode", "carry", "index", "count", "src", "obj", "dst", "callee", "nxt", "L1"]
    if rng.random() < .05:
        ids[rng.randrange(len(ids))] = rng.choice(ids)
    flag, mode, carry, index, count, src, obj, dst, call, nxt, label = ids
    srcoff, byteoff, modeoff, modeval, destoff = (number(rng) for _ in range(5))
    body = (f"    s32 {flag}; s32 {mode}; s32 {carry}; u32 {index}; u8 {count};\n"
            f"    {count} = M2C_FIELD(M2C_FIELD(&{src}, void **, {srcoff}), u8 *, {byteoff});\n"
            f"    {mode} = M2C_FIELD({obj}, s32 *, {modeoff});\n    {index} = 1;\n    if ({count} != 0) {{\n"
            f"        {flag} = ({mode} != 0) & ({mode} != {modeval});\n        {carry} = 1U < 2U;\n        do {{\n"
            f"            if ({carry} == 0) {{\n                if ({flag} != 0) {{ goto {label}; }}\n            }} else {{\n{label}:\n"
            f"                M2C_FIELD(&{dst}, s32 *, {destoff}) = {call}({obj}, {index} & 0xFF);\n                {nxt}({obj});\n            }}\n"
            f"            {index} += 1;\n            {carry} = {index} < 2U;\n        }} while ({count} >= {index});\n    }}\n")
    r = rng.random()
    if r < .05:
        body = body.replace("1U < 2U", "1U < 3U")
    elif r < .08:
        body = body.replace(f"    {index} = 1;\n", f"    /* c */ {index} = 1;\n")
    elif r < .1:
        body = body.replace(f"{index} = 1;", f"{index} = 2;")
    param = obj if rng.random() < .95 else "other"
    src_text = rng.choice([DEFINE] * 14 + ["", "#define M2C_FIELD(a, b, c) 0\n"]) + f"void {NAME}(void *{param}) {{\n" + body + "}" + rng.choice([""] * 9 + ["\n"])
    if rng.random() < .05:
        src_text = f"#define {rng.choice(ids)} 1\n" + src_text
    left = list(TARGET)
    right = list(CANDIDATE)
    if rng.random() < .1:
        left.pop(rng.randrange(len(left)))
    if rng.random() < .1:
        right.pop(rng.randrange(len(right)))
    if rng.random() < .15:
        left[0] = left[0].replace("$v1", "0x1")
    rows = [[rng.choice([" ", "-", "<", ">"]), l, ""] for l in left] + [[rng.choice([" ", "+"]), "", r2] for r2 in right]
    if rng.random() < .3:
        rows.append([" ", "jr $ra", "jr $ra"])
    rng.shuffle(rows) if rng.random() < .1 else None
    return [src_text, NAME if rng.random() < .97 else "g", "" if rng.random() < .95 else "#undef M2C_FIELD\n", rows]


FUNCTIONS = {"measured_carried_loop_test.variants": args}
