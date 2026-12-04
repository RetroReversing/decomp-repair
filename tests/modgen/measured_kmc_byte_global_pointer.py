"""Generators for measured_kmc_byte_global_pointer (tests/module_diff.py): the observed byte-global update asm as diff rows, with a draft body."""


def variants(rng):
    g = rng.choice(["D_80001000", "gByte", "g_flag"])
    call = rng.choice(["func_80002000", "notify"])
    amount = rng.choice(["1", "2", "0x10", "7"])
    arg = rng.choice(["3", "0x20", "9"])
    left = ["addiu $sp, $sp, -24", "sw $ra, 16($sp)", f"lui $v1, %hi({g})", f"addiu $v1, $v1, %lo({g})",
            "lbu $v0, ($v1)", f"addiu $v0, $v0, -{amount}".replace("-0x10", "-0x10"), "sb $v0, ($v1)",
            f"jal {call}", f"addiu $a0, $zero, {arg}", "lw $ra, 16($sp)", "jr $ra", "addiu $sp, $sp, 24"]
    if rng.random() < .1:
        left[2 + rng.randrange(8)] = rng.choice(["nop", "move $v0, $v1"])
    left.insert(8, "nop") if rng.random() < .0 else None
    rows = [[" ", l, l] for l in left]
    rows.append(["r", "", "nop"])
    rows[3] = ["r", f"addiu $v1, $v1, %lo({g})", "" if rng.random() < .9 else f"addiu $v1, $v1, %lo({g})"]
    if rng.random() < .05:
        rows.pop()
    if rng.random() < .05:
        rows[3][1] = ""
    body_g = g if rng.random() < .93 else "other"
    body_amount = amount if rng.random() < .93 else "5"
    body_arg = arg if rng.random() < .93 else "4"
    body = f"    {body_g} -= {body_amount};\n    {call}({body_arg});\n"
    if rng.random() < .05:
        body = body.replace("-=", "+=")
    decl = rng.choice([f"extern u8 {g};"] * 9 + [f"extern s8 {g};"])
    proto = f"void fn(void)" if rng.random() < .95 else "int fn(void)"
    extra = rng.choice([""] * 8 + ["volatile int v;", "u8 *__repair_byte_ptr;"])
    src = f"{decl}\nvoid {call}(s32 a);\n{proto}\n{{\n    {extra}\n{body}}}\n"
    return [src, "fn" if rng.random() < .95 else "nope", "", [tuple(r) for r in rows]]


FUNCTIONS = {"measured_kmc_byte_global_pointer.variants": variants}
