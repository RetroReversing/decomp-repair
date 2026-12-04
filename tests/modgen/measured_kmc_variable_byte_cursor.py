"""Generators for measured_kmc_variable_byte_cursor (tests/module_diff.py): the one-or-two byte read asm rows and a draft with a cursor."""


def variants(rng):
    field = rng.choice(["4", "12", "0x10"]).replace("0x10", "16")
    left = ["lbu $a2, ($a1)", "andi $v0, $a2, 128", "beqz $v0, 36", "addiu $a1, $a1, 1", "lbu $v1, ($a1)", "addiu $a1, $a1, 1",
            "andi $v0, $a2, 127", "sll $v0, $v0, 8", "or $a2, $v1, $v0", f"sh $a2, {field}($a0)", "jr $ra", "move $v0, $a1"]
    if rng.random() < .08:
        left[rng.randrange(12)] = "nop"
    rows = [[" ", l, l] for l in left]
    if rng.random() < .93:
        rows[3] = ["r", left[3], "addiu $a3, $a1, 1"]
        rows[5] = ["r", left[5], ""] if rng.random() < .93 else ["r", left[5], "nop"]
    rows.append(["r", "", "nop"])
    dest, inp, cur, val = rng.choice([("dst", "src", "cur", "val"), ("a", "b", "c", "d"), ("a", "b", "b", "d")])
    df = field if rng.random() < .93 else "8"
    body = (f"    short {val}; void *{cur};\n    {val} = M2C_FIELD({inp}, u8 *, 0);\n    {cur} = {inp} + 1;\n"
            f"    if ({val} & 0x80) {{\n        {cur} += 1;\n        {val} = M2C_FIELD({inp}, u8 *, 1) | (({val} & 0x7F) << 8);\n    }}\n"
            f"    M2C_FIELD({dest}, s16 *, {df}) = (s16) {val};\n    return {cur};\n")
    vol = rng.choice([""] * 9 + ["    volatile int z;\n"])
    sig = f"void *fn(void *{dest}, void *{inp})" if rng.random() < .94 else f"void *fn(void *{inp}, void *{dest})"
    src = f"{sig}\n{{\n{vol}{body}}}\n"
    return [src, "fn" if rng.random() < .96 else "nope", "", [tuple(r) for r in rows]]


FUNCTIONS = {"measured_kmc_variable_byte_cursor.variants": variants}
