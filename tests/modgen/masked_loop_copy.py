"""Generators for masked_loop_copy: assembly with `andi $v0, $a0, 0xff` / `sll ..., 4` / `move`, and C with `u8 phase; phase = x & 0xFF; ... cursor = M2C_FIELD(..); while (cursor != NULL) { if (M2C_FIELD(..) == phase)`."""
NAME = "func_80001234"


def asm(rng):
    reg = rng.choice(["$v0", "$t1", "$s2"])
    rows = [f"/* 0 */ andi {reg}, $a0, {rng.choice(['0xff', '255', '0xFF', '0xff', '255', '0xff', '0xff', '0xff', '255', '0x7f'])}"]
    for _ in range(rng.randint(0, 2)):
        rows.append(rng.choice(["nop", "lw $t0, 4($a1)", "addiu $sp, $sp, -8", "  jr   $ra"]))
    if rng.random() < .9:
        rows.append(f"sll $t2, {rng.choice([reg] * 9 + ['$t3'])}, {rng.choice(['4', '0x4', '4', '4', '3'])}")
    for _ in range(rng.randint(0, 6)):
        rows.append(rng.choice(["nop", "lw $t0, 4($a1)", "beqz $t0, 4"]))
    if rng.random() < .9:
        rows.append(f"{rng.choice(['move', 'addu'])} $s1, {reg}{rng.choice(['', ', $zero'])}")
    if rng.random() < .1:
        rows.insert(rng.randrange(len(rows)), "ANDI $t9, $t9, 0xFF")
    return rng.choice(["\n", "\r\n", "\n\n"]).join(rows)


def variants(rng):
    ph = rng.choice(["phase", "ph", "x"])
    cur = rng.choice(["cursor", "node"])
    decl = rng.choice(["    u8 %s;\n", "    u8 %s;\n", "  u8   %s ;\n", "    u16 %s;\n"]) % ph
    mask = rng.choice(["a0 & 0xFF", "(a0 & 0xff)", "a0 & 255", "a0 & 0xFF", "(a0 & 0xff)", "a0 & 255", "a0 & 0xF", "(a0) & 0xff"])
    mid = rng.choice(["    t = %s * 0x10;\n"] * 5 + ["    t = %s * 16;\n"] * 3 + ["    t = %s * 3;\n", "    %s += 1;\n", "    t = %s * 0x10;\n    %s++;\n"]).replace("%s", ph)
    loop = (f"    {cur} = M2C_FIELD(D_1, void**, 8);\n    while ({cur} != NULL) {{\n        if (M2C_FIELD({cur}, u8*, 4) == {ph}) {{\n            z();\n        }}\n    }}\n")
    if rng.random() < .1:
        loop = loop.replace("!= NULL", "!= 0")
    extra = rng.choice([""] * 12 + [f"    use({ph});\n", "    volatile s32 v;\n", "    goto out;\n"])
    body = decl + f"    {ph} = {mask};\n" + mid + loop + extra
    flags = rng.choice([["-mgp32", "-O2"], ["-mgp32"], ["-mgp32", "-O2"], ["-mgp32"], ["-O2"], [], ("-mgp32",)])
    head = rng.choice(["void %s(s32 a0) {", "s32 %s(s32 a0)\n{"]) % NAME
    return [head + "\n" + body + "}\n", NAME if rng.random() < .96 else "other", asm(rng) if rng.random() < .95 else None, list(flags)]


FUNCTIONS = {"masked_loop_copy.variants": variants}
