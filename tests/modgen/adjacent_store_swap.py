"""Generators for adjacent_store_swap (tests/module_diff.py): a function ending in stores of locals to globals or fields,
with a target listing whose store order and registers decide whether the pair is offered."""
REGS = ["$s0", "$s1", "$s2", "$s3", "$fp", "$a0", "$a1", "$v0", "$zero", "$f2", "$at"]
GLOBALS = ["D_80100000", "D_80100004", "D_80100008"]


def args(rng):
    use_fields = rng.random() < .3
    n = rng.randint(1, 4)
    lv = []
    for i in range(n):
        if use_fields:
            base = rng.choice(["arg1"] * 5 + ["arg2"])
            lv.append((f"M2C_FIELD({base}, s32 *, 0x{0x10 + 4 * rng.choice([i, i, 0, 1]):x})", 0x10))
        else:
            lv.append((rng.choice(GLOBALS), 0))
    temps = [rng.choice(["temp_s0", "temp_s1", "temp_s2", "arg0", "5"]) for _ in range(n)]
    ext = "".join(f"extern s32 {g};\n" for g in GLOBALS) if not use_fields and rng.random() < .8 else ""
    stmts = [f"    {l[0]} = {t};" for l, t in zip(lv, temps)]
    if rng.random() < .15:
        stmts.insert(rng.randint(0, len(stmts)), "    foo();")
    if rng.random() < .3:
        stmts.append("    return;")
    src = ext + "void func_80050000(s32 arg0, s32 *arg1) {\n    s32 temp_s0;\n    s32 temp_s1;\n    s32 temp_s2;\n\n    temp_s0 = f(arg0);\n" + "\n".join(stmts) + "\n}\n"
    asm = []
    order = list(range(n))
    if rng.random() < .5:
        rng.shuffle(order)
    regs = rng.sample(REGS, n)
    for i in order:
        l = lv[i][0]
        if use_fields:
            off = l.split("0x")[1].rstrip(") ")
            off = int(off.split(")")[0], 16)
            asm.append(f"    /* 44 */  sw        {regs[i]}, 0x{off:x}($a1)")
        else:
            asm.append(f"    /* 44 */  lui       $at, %hi({l})")
            asm.append(f"    /* 48 */  sw        {regs[i]}, %lo({l})($at)")
        if rng.random() < .1:
            asm.append("    /* 4c */  swc1      $f0, 0x4($sp)")
    asm.append("    jr $ra")
    listing = "glabel func_80050000\n" + "\n".join(asm) + "\nendlabel func_80050000\n"
    if rng.random() < .05:
        listing = ""
    return [src, rng.choice(["func_80050000"] * 19 + ["nope"]), "", rng.choice(["mips"] * 19 + ["arm"]), listing]


FUNCTIONS = {"adjacent_store_swap.variants": args}
