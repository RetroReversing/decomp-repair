"""Generators for measured_kmc_byte_cursor_return.variants (tests/module_diff.py): a byte read through a cursor returned plus one."""


def noise(rng):
    return rng.choice(["nop", "addiu $sp, $sp, -0x18", "sw $ra, 0x14($sp)", "lw $a0, 0x10($a1)", "jr $ra", "addu $v0, $a0, $a1",
                       "lbu $t0, 0x0($a0)", "sll $v0, $v0, 0x2", "li $a1, 0x00ff"])


def rows(rng):
    r = []
    for _ in range(rng.randint(0, 5)):
        r.append((" ", noise(rng), noise(rng)))
    need = [("r", "addiu $a1, $a1, 1", ""), ("r", "move $v0, $a1", "addiu $v0, $a1, 1"), ("r", "lbu $v0, ($a1)", "lbu $v0, ($a1)")]
    if rng.random() < .85:
        r += need[:2]
    else:
        r += [rng.choice(need)]
        if rng.random() < .5:
            r[-1] = (r[-1][0], r[-1][1], "x")
    if rng.random() < .1:
        r[len(r) - 1] = (" ",) + r[-1][1:]
    first = rng.choice(["lbu $v0, ($a1)", "lbu $v0, 0($a1)", "lbu  $v0, 0x0($a1)", "lbu $v0, 1($a1)"])
    if rng.random() < .9:
        r.append((" ", first, first))
    for _ in range(rng.randint(0, 3)):
        r.insert(rng.randint(0, len(r)), (rng.choice([" ", "r", "+"]), noise(rng), noise(rng) if rng.random() < .8 else ""))
    if rng.random() < .1:
        r.insert(0, ("r", "li $a1, 0xg", "li $a1, 0x١"))
    return [tuple(x) for x in r]


def variants(rng):
    cur = rng.choice(["arg0", "cursor", "p"])
    byte = rng.choice(["temp_v0", "b", "c"])
    ctype = rng.choice(["u8", "unsigned char", "s8", "u8", "u8"])
    mid = rng.choice(["", "", "    x = 1;\n", "    f(%s);\n" % cur, "    %s;\n" % byte])
    ret = rng.choice(["return %s + 1;" % cur, "return %s + 1;" % cur, "return %s;" % cur, "return %s + 2;" % cur, "return  %s  +  1 ;" % cur])
    read = rng.choice(["%s = *%s;" % (byte, cur), "%s = * %s ;" % (byte, cur), "%s = %s[0];" % (byte, cur)])
    extra = rng.choice(["", "", "    %s = *%s;\n" % (byte, cur), "    u8 %s[4];\n" % byte, "    volatile int v;\n", "    goto x;\n"])
    src = "u8 *func_80001000(%s *%s)\n{\n    u8 %s;\n%s    %s\n%s%s    %s\n}\n" % (ctype, cur, byte, extra, read, mid, "", ret)
    return [src, "func_80001000" if rng.random() < .96 else "nope", "", rows(rng)]


FUNCTIONS = {"measured_kmc_byte_cursor_return.variants": variants}
