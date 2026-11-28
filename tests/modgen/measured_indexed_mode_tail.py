"""Generators for measured_indexed_mode_tail (tests/module_diff.py): the two-mode indexed table lookup in M2C_FIELD form plus listings."""
from . import common


def listing(rng, glob, first, second, m1, m2, callee):
    g2 = glob if rng.random() < .95 else "other_glob"
    tgt = [f"lui $v0, %hi({glob})", f"lw $v0, %lo({glob})($v0)", "andi $a0, $a0, 0xff", "sll $v1, $a0, 2", "addu $v1, $v1, $a0", "sll $v1, $v1, 2",
           "sw $ra, 0x14($sp)", "addu $v1, $v0, $v1", f"lw $v0, {first}($v1)", "bne $a1, $v0, .L1", "nop", "j .L2", f"lui $a1, {m1}",
           f"lw $v0, {second}($v1)", "bne $a1, $v0, .L3", "move $v0, $zero", f"lui $a1, {m2}", f"jal {callee}", "nop", "sll $v0, $v0, 0x18"]
    cand = [f"lui $v1, %hi({g2})", f"lw $v1, %lo({g2})($v1)", "andi $a0, $a0, 0xff", "sll $v0, $a0, 2", "addu $v0, $v0, $a0", "sll $v0, $v0, 2", "jr $ra"]
    if rng.random() < .1:
        del tgt[rng.randrange(len(tgt))]
    rows = []
    for i in range(max(len(tgt), len(cand))):
        rows.append([hex(0x80001000 + 4 * i), tgt[i] if i < len(tgt) else "", cand[i] if i < len(cand) else ""])
    return rows


def args(rng):
    glob = rng.choice(["D_80123456", "gTable"])
    callee = rng.choice(["func_8001", "do_mode"])
    first, second = rng.choice([("0x4", "0x8"), ("4", "8"), ("0x10", "0x14")])
    m1, m2 = rng.choice([("0x1", "0x2"), ("1", "2"), ("0x10", "0x20")])
    v = lambda x: x if x.startswith("0x") else x
    shift = lambda x: hex(int(x, 0) << 16)
    # the source carries the mode already shifted by 16 (lui), as the module checks
    sm1, sm2 = shift(m1), shift(m2)
    if rng.random() < .1:
        sm1 = m1
    stride = rng.choice(["20", "0x14", "20", "20", "24"])
    n = {k: k + rng.choice(["", "", "", "_"]) for k in ["idx", "entry", "mode", "res"]}
    ia, key = rng.choice([("arg0", "arg1"), ("a", "k"), ("arg0", "arg0")])
    s1 = rng.choice(["{", " {"])
    body = (f"    M2C_UNK {n['mode']};\n    s32 {n['idx']};\n    s8 {n['res']};\n    void *{n['entry']};\n\n"
            f"    {n['idx']} = {ia} & 0xFF;\n"
            f"    {n['entry']} = (void *) ({glob});\n"
            f"    {n['entry']} = (void *) ((char *) {n['entry']} + (s32) (({n['idx']} * {stride})));\n"
            f"    if ({key} == M2C_FIELD({n['entry']}, s32 *, {first})) {{\n        {n['mode']} = {sm1};\n        goto done;\n    }}\n"
            f"    {n['res']} = 0;\n"
            f"    if ({key} == M2C_FIELD({n['entry']}, s32 *, {second})) {{\n        {n['mode']} = {sm2};\ndone:\n        {n['res']} = {callee}({n['idx']}, {n['mode']});\n    }}\n"
            f"    return {n['res']};\n")
    if rng.random() < .1:
        body = body.replace("goto done", rng.choice(["goto elsewhere", "goto done; /* c */"]))
    if rng.random() < .08:
        body = body.replace("s32 " + n["idx"] + ";", "s32 " + n["idx"] + "; s32 " + n["idx"] + ";")
    ext = f"extern s32 {glob};\n" if rng.random() < .93 else ""
    pre = ext + ("#define " + rng.choice([glob, ia, "other"]) + " 1\n" if rng.random() < .05 else "")
    sig = rng.choice([f"s8 func_80001000(s32 {ia}, s32 {key})", f"s8 func_80001000(s32 {ia}, s32 {key})", f"s32 func_80001000(s32 {ia}, s32 {key})"])
    src = f"{pre}{sig} {{\n{body}}}" + rng.choice(["", "", "\n"])
    header = rng.choice(["", "", "#define " + n["mode"] + " 2\n", "int __repair_index_base;"]) if rng.random() < .15 else ""
    return [src, "func_80001000", header, listing(rng, glob, first, second, m1, m2, callee)]


FUNCTIONS = {"measured_indexed_mode_tail.variants": args}
