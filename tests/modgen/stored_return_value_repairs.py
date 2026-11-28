"""Generators for stored_return_value_repairs (tests/module_diff.py)."""
NAME = "func_80001234"


def variants(rng):
    g = rng.choice(["gSeed", "D_80002000", "gCount"])
    k = rng.random()
    indent = rng.choice(["    ", "\t", "  "])
    ret = rng.choice(["void", "static void", "void", "s32"])
    extern = rng.choice(["", "extern u32 %s;\n" % g, "extern s16 %s;\n" % g, "extern int *%s;\n" % g])
    if k < .5:
        stmts = ["%sx = rand();" % indent, "%s%s = x * 3;" % (indent, g)]
        if rng.random() < .2:
            stmts.insert(1, "%sreturn;" % indent)
        asm = ["lw $v0, 0($a0)", "sw $v0, %%lo(%s)(1)" % g]
        if rng.random() < .3:
            asm = ["sw $a1, %%lo(%s)($at)" % g] + asm
        reg = rng.choice(["v0", "v0", "a1"])
        asm = ["addu $v0, $a0, $a1", "sw $%s, %%lo(%s)($at)" % (reg, g)]
        if rng.random() < .3:
            asm.append("addiu $v0, $v0, 1")
        if rng.random() < .15:
            asm = ["jr $ra"]
    else:
        lv = rng.choice(["M2C_FIELD(arg0, s32 *, 0)", "p->count", "*(s32 *) arg0", "gCounter"])
        again = lv if rng.random() < .85 else "other"
        t = rng.choice(["(s32) ", "", "(u8) "])
        op = rng.choice(["-", "+"])
        stmts = ["%s%s = %s(%s %s 1);" % (indent, lv, t, again, op)]
        if rng.random() < .3:
            stmts.insert(0, "%sfoo();" % indent)
        slot = rng.choice(["0($a0)", "4($a0)"])
        asm = ["lw $v0, %s" % slot, "addiu $v1, $v0, -1", "sw $v1, %s" % rng.choice([slot, "8($a0)"])]
        if rng.random() < .2:
            asm = ["sw $v0, %s" % slot, "lw $v0, %s" % slot]
        if rng.random() < .2:
            asm.append("addu $v0, $v0, $a1")
    if rng.random() < .1:
        stmts.append("%sreturn 1;" % indent) if k < .5 else None
    src = "%s%s %s(s32 *arg0) {\n%s\n}\n" % (extern, ret, NAME, "\n".join(stmts))
    asmtext = "\n".join(asm) + ("\n" if rng.random() < .5 else "")
    if rng.random() < .05:
        asmtext = ""
    return [src, NAME if rng.random() < .95 else "zz", asmtext]


FUNCTIONS = {"stored_return_value_repairs.variants": variants}
