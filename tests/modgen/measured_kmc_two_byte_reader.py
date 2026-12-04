"""Generators for measured_kmc_two_byte_reader (tests/module_diff.py): the two-byte cursor read asm rows and a draft with its pointer updates."""


def variants(rng):
    field = rng.choice(["4", "12", "0"])
    left = [f"lw $a1, {field}($a0)", "addiu $v0, $a1, 1", f"sw $v0, {field}($a0)", "lbu $v0, ($a1)", "addiu $v1, $a1, 2",
            f"sw $v1, {field}($a0)", "lbu $v1, 1($a1)", "sll $v0, $v0, 8", "or $v0, $v0, $v1", "sll $v0, $v0, 16",
            "jr $ra", "sra $v0, $v0, 16"]
    if rng.random() < .08:
        left[rng.randrange(12)] = "nop"
    rows = [[" ", l, l] for l in left]
    if rng.random() < .93:
        rows[4] = ["r", left[4], ""]
        rows[5] = ["r", left[5], ""] if rng.random() < .93 else ["r", left[5], "nop"]
    arg, ptr = rng.choice([("arg0", "temp_a1"), ("p", "q"), ("p", "p")])
    df = field if rng.random() < .93 else "8"
    f = f"M2C_FIELD({arg}, void **, {df})"
    body = (f"    void *{ptr};\n    {ptr} = {f};\n    {f} = (void *) ({ptr} + 2);\n    {f} = (void *) ({ptr} + 1);\n"
            f"    return (s16) ((M2C_FIELD({ptr}, u8 *, 0) << 8) | M2C_FIELD({ptr}, u8 *, 1));\n")
    vol = rng.choice([""] * 9 + ["    volatile int z;\n"])
    sig = f"s16 fn(void *{arg})" if rng.random() < .94 else f"s16 fn(void *{ptr})"
    src = f"{sig}\n{{\n{vol}{body}}}\n"
    return [src, "fn" if rng.random() < .96 else "nope", "", [tuple(r) for r in rows]]


FUNCTIONS = {"measured_kmc_two_byte_reader.variants": variants}
