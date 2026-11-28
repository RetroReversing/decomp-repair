"""Generators for stack_byte_init_repairs (tests/module_diff.py): a print call over a stack buffer with a byte store."""


def variants(rng):
    start = rng.choice([24, 0x18, 16, 20, 12, 28])
    slot = start + rng.choice([7, 7, 4, 8, 3, 60])
    saved_at = rng.choice([44, 40, 48, 100])
    fmt = rng.choice(["fmt", "str_80001234"])
    call, use = rng.choice([("print", "use"), ("print", "print"), ("a", "b")])
    pre = [("sw $ra, %d($sp)" % saved_at), ("sw $s0, %d($sp)" % (saved_at - 4)), "sw $s7, 0x%x($sp)" % (saved_at - 8), "addu $s0, $a0, $zero"]
    if rng.random() < .1:
        pre = ["nop"]
    rows = [[" ", t, ""] for t in pre]
    base = rng.choice([hex(start), str(start)]) if rng.random() < .3 else str(start)
    rows += [[" ", f"addiu $a0, $sp, {base}", ""], [" ", f"lui $a1, %hi({fmt})", ""], [" ", f"addiu $a1, $a1, %lo({fmt})", ""],
             ["<", f"sb $zero, {slot}($sp)", ""], [" ", f"jal {call}", ""], [" ", "nop", ""], [" ", "nop", ""], [" ", "move $a2, $s0", ""],
             [" ", "nop", ""], [" ", f"jal {use}", ""], [" ", f"addiu $a3, $sp, {start if rng.random() < .93 else start + 4}", ""], [" ", "lw $ra, 0($sp)", ""]]
    if rng.random() < .1:
        rows[len(pre) + 2][1] = "addiu $a1, $a1, %lo(other)"
    if rng.random() < .08:
        rows[len(pre) + 3][0] = " "
    if rng.random() < .08:
        rows[len(pre) + 3][2] = "nop"
    if rng.random() < .05:
        rows[len(pre) + 1][0] = ">"
    if rng.random() < .05:
        rows = rows[:len(pre) + 6]
    bn, sn = "sp%X" % start, "sp%X" % slot
    parts = [f"M2C_UNK {bn};", f"s8 {sn};", "s32 other;" if rng.random() < .3 else "", f"{sn} = 0;",
             f"{call}(&{bn}, &{fmt}, x);" if rng.random() < .93 else f"{call}(&{bn}, &other, x);", "go();",
             f"{use}(a, b, c, &{bn});" if rng.random() < .93 else f"{use}(a, b, c, {bn});"]
    if rng.random() < .1:
        parts.insert(rng.randint(0, 4), rng.choice([f"{bn} = 1;", f"{sn} = 2;", "__repair_print_buffer x;"]))
    if rng.random() < .1:
        parts.insert(4, f"{call}(1, 2, 3, 4);")
    body = "\n    ".join(p for p in parts if p)
    source = f"void func(void) {{\n    {body}\n}}\n"
    return [source, "func" if rng.random() < .96 else "gone", rng.choice(["", "", "int h;"]), [tuple(r) for r in rows]]


FUNCTIONS = {"stack_byte_init_repairs.variants": variants}
