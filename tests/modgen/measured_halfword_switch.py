"""Generators for measured_halfword_switch.variants (tests/module_diff.py): a halfword state table addressed by a 0x64 stride."""


def noise(rng):
    return rng.choice(["nop", "addiu $sp, $sp, -0x18", "sw $ra, 0x14($sp)", "lw $a0, 0x10($a1)", "jr $ra", "li $a1, 0x00ff"])


def variants(rng):
    table = rng.choice(["D_80001000", "gStates", "tbl"])
    n = rng.randint(50, 160) if rng.random() < .94 else rng.choice([49, 161])
    r = [(" ", noise(rng), noise(rng)) for _ in range(n)]
    load = ["andi $v1, $a1, 65535", "sll $v0, $v1, 1", "addu $v0, $v0, $v1", "sll $v0, $v0, 3", "addu $v0, $v0, $v1", "sll $v0, $v0, 2",
            "lui $v1, %%hi(%s)" % table, "addu $v1, $v1, $v0", "lhu $v1, %%lo(%s)($v1)" % table]
    if rng.random() < .05:
        load[0] = "andi $v1, $a1, 0xffff"
    if rng.random() < .05:
        load[3] = "sll $v0, $v0, 4"
    store = ["addiu $v0, $zero, 1", "lui $at, %%hi(%s)" % (table if rng.random() < .96 else "other"), "addu $at, $at, $v1", "j func_80001000+%d" % rng.choice([8, 16, 0x24]),
             "sh $v0, %%lo(%s)($at)" % table]
    at = rng.randint(0, n - len(load) - len(store) - 4)
    for i, line in enumerate(load):
        r[at + i] = (" ", line, line)
    for i, line in enumerate(store):
        r[at + len(load) + 2 + i] = (" ", line, line)
    if rng.random() < .93:
        r[1] = ("r", "sll $v0, $v0, 2", "sll $v0, $v0, 4")
    if rng.random() < .93:
        r[2] = ("r", "sh $v0, %%lo(%s)($at)" % table, "sw $v0, %%lo(%s)($at)" % table)
    arg = rng.choice(["arg1", "state"])
    e1 = "*(&%s + ((%s & 0xFFFF) * 0x64))" % (table, arg)
    e2 = e1 if rng.random() < .94 else e1.replace("0x64", "0x60")
    between = rng.choice([";\n    switch (x) {\n    case 0:\n        y = 1;\n        break;\n    }\n    ", ";switch(x){case 0:break;}", "; foo();\n    "])
    after = rng.choice([" = 1;", " = 1;", " = 2;", "= 1 ;"])
    ext = rng.choice(["extern M2C_UNK %s;\n" % table] * 5 + ["extern s32 %s;\n" % table, ""])
    src = "%svoid func(s32 x, s32 %s)\n{\n    %s%s%s%s\n}\n" % (ext if rng.random() < .5 else "", arg, e1, between, e2, after)
    if rng.random() < .03:
        src = src.replace(arg + ")", "u32 " + arg + ")", 1)
    header = ext if (ext not in src) else ""
    return [src, "func" if rng.random() < .97 else "nope", header, r]


FUNCTIONS = {"measured_halfword_switch.variants": variants}
