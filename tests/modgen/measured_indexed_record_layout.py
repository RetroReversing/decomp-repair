"""Generators for measured_indexed_record_layout (tests/module_diff.py): `void f(s32 index)` over three related `D_XXXXXXXX` externs (base,
base + 0x174, base + 0x17C) and the five calls, with 35 to 65 target/candidate rows naming them."""
from .wave3_m_common import NAME


def args(rng):
    base = rng.choice([0x80100000, 0x8011A000])
    sym = lambda a: f"D_{a:08X}"
    b, d, f = sym(base), sym(base + 0x174), sym(base + 0x17C)
    if rng.random() < .05:
        d = sym(base + 0x178)
    if rng.random() < .03:
        b = "gBase"
    idx = rng.choice(["index", "idx"])
    calls = ["check", "load", "set", "play", "stop"]
    if rng.random() < .05:
        calls[1] = "check"
    src = (f"extern M2C_UNK {b};\nextern M2C_UNK {d};\nextern M2C_UNK {f};\n\nvoid {NAME}(s32 {idx}) {{\n"
           f"    s32 offset;\n    void *seq;\n    void *player;\n\n    offset = {idx} * 0x184;\n    player = offset + &{b};\n"
           f"    if ({calls[0]}(player) == 0) {{\n        seq = offset + (&{b} + 0x7C);\n        {calls[1]}(seq, *(&{d} + offset));\n"
           f"        {calls[2]}(player, seq);\n        {calls[3]}(player);\n        return;\n    }}\n    {calls[4]}(player);\n"
           f"    *(&{f} + offset) = *(&{f} + offset) | 2;\n}}\n")
    r = rng.random()
    if r < .05:
        src = src.replace("    offset = ", "    /* x */ offset = ")
    elif r < .08:
        src = src.replace("extern M2C_UNK " + b + ";", "extern int " + b + ";")
    left = ["addiu $sp, $sp, -0x28", "sw $s1, 0x1c($sp)", "sll $s1, $v0, 2", "addiu $s0, $s0, 0x7C", f"lui $s2, %hi({b})", f"lui $s3, %hi({d})",
            f"lui $s4, %hi({f})"] + [f"jal {c}" for c in dict.fromkeys(calls)] + ["nop"] * rng.randint(15, 30)
    right = ["sll $s1, $v0, 4", "addiu $sp, $sp, -40"] + ["nop"] * 10
    if rng.random() < .08:
        left[2] = "sll $s1, $v0, 3"
    if rng.random() < .08:
        right[0] = "sll $s1, $v0, 5"
    if rng.random() < .05:
        left.pop(rng.randrange(4, 9))
    n = max(len(left), len(right)) if rng.random() < .9 else rng.choice([34, 66])
    rows = [[rng.choice([" ", "<", ">", "-"]), left[i] if i < len(left) else "", right[i] if i < len(right) else ""] for i in range(n)]
    hdr = rng.choice([""] * 18 + [f"extern int {b};", "int __repair_record;"])
    return [src, NAME if rng.random() < .97 else "g", hdr, rows]


FUNCTIONS = {"measured_indexed_record_layout.variants": args}
