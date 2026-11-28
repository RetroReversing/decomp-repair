"""Generators for measured_loop_delta_snapshot (tests/module_diff.py): the bounded field loop in M2C_FIELD form plus target/candidate listings."""
from . import common

NUMS = ["0x10", "0x14", "16", "0x20", "0x44", "8", "0x100", "012"]


def src(rng, g, d, f, clear, count, fn="func_80001000"):
    n = {k: rng.choice([k] * 4 + [k + "_", "v_" + k]) for k in ["temp", "index", "minimum", "cursor", "owner", "out"]}
    if rng.random() < .08:
        n["temp"] = n["index"]
    if rng.random() < .05:
        n["out"] = "owner"
    sp = rng.choice([" ", "  ", "\n    "])
    body = (f"    u32 {n['temp']};{sp}u32 {n['index']};{sp}u32 {n['minimum']};{sp}void *{n['cursor']};\n"
            f"    {n['minimum']} = -1U;\n"
            f"    if (M2C_FIELD({n['owner']}, u32 *, {g}) == 0) {{\n        return 0;\n    }}\n"
            f"    {n['index']} = 0;\n    {n['cursor']} = {n['owner']};\n"
            f"loop:\n    {{\n"
            f"        if (((u32) M2C_FIELD({n['owner']}, u32 *, {g}) >> {n['index']}) & 1) {{\n"
            f"            if (M2C_FIELD({n['owner']}, s32 *, {clear}) != 0) {{\n"
            f"                M2C_FIELD({n['cursor']}, u32 *, {f}) = (u32) (M2C_FIELD({n['cursor']}, u32 *, {f}) - M2C_FIELD({n['owner']}, s32 *, {d}));\n"
            f"            }}\n"
            f"            {n['temp']} = M2C_FIELD({n['cursor']}, u32 *, {f});\n"
            f"            if ({n['temp']} < {n['minimum']}) {{\n                {n['minimum']} = {n['temp']};\n            }}\n"
            f"        }}\n"
            f"        {n['index']} += 1;\n        {n['cursor']} += 4;\n    }}\n"
            f"    if ({n['index']} < {count}U) goto loop;\n"
            f"    M2C_FIELD({n['owner']}, s32 *, {clear}) = 0;\n"
            f"    *{n['out']} = {n['minimum']};\n    return 1;\n")
    if rng.random() < .1:
        body = body.replace("return 1;", rng.choice(["asm(\"nop\");\n    return 1;", "return 2;", "volatile_x = 1;\n    return 1;"]))
    if rng.random() < .06:
        body = body.replace("goto loop", "goto other")
    sig = f"s32 {fn}(void *{n['owner']}, u32 *{n['out']})"
    if rng.random() < .1:
        sig = rng.choice([f"s32 {fn}(void *{n['owner']}, s32 *{n['out']})", f"s32 {fn}(u8 *{n['owner']}, u32 *{n['out']})"])
    pre = rng.choice(["", "", "#define " + rng.choice(["temp", "owner", "other"]) + " 1\n"]) if rng.random() < .15 else ""
    return f"{pre}{sig} {{\n{body}}}" + rng.choice(["", "", "", "\n"]), fn


def listing(rng, g, d, f):
    tg = rng.choice([g] * 8 + ["0x8"])
    td = rng.choice([d] * 8 + ["0xc"])
    tf = rng.choice([f] * 8 + ["0x9"])
    tgt = [f"lw $v0, {tg}($a0)", f"lw $t1, {td}($a0)", "bnez $v0, .L1", "addiu $t0, $zero, -1", "nop", f"lw $v0, {tf}($a2)", "subu $v0, $v0, $t1", f"sw $v0, {tf}($a2)"]
    cf = rng.choice([f] * 8 + ["0x9"])
    cd = rng.choice([d] * 8 + ["0xc"])
    cand = [f"lw $v0, {cf}($a2)", f"lw $v1, {cd}($a0)", "subu $v0, $v0, $v1", f"sw $v0, {cf}($a2)"]
    if rng.random() < .1:
        cand = cand[:2] + cand[3:]
    rows = []
    for i in range(max(len(tgt), len(cand))):
        a = tgt[i] if i < len(tgt) else ""
        b = cand[i] if i < len(cand) else ""
        rows.append([hex(0x80001000 + 4 * i), rng.choice(["", " ", "  "]) + a, b])
    return rows


def args(rng):
    g, d, f, clear = rng.choice([("0x10", "0x14", "0x20", "0x18"), ("16", "20", "32", "24"), ("0x10", "0x40", "0x20", "0x18"),
                                 ("0x4", "0x8", "0x30", "0x6"), ("0x10", "0x20", "0x20", "0x18")])
    count = rng.choice(["8", "32", "33", "0", "4", "0x10"])
    if rng.random() < .02:
        d = rng.choice(NUMS)
    source, fn = src(rng, g, d, f, clear, count)
    header = rng.choice(["", "", "#define x 1\n", "#define index 2\n", "int __repair_delta_snapshot;\n"]) if rng.random() < .3 else ""
    return [source, fn if rng.random() < .95 else "missing", header, listing(rng, g, d, f)]


FUNCTIONS = {"measured_loop_delta_snapshot.variants": args}
