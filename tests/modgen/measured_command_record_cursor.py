"""Generators for measured_command_record_cursor (tests/module_diff.py): the command-cursor asm rows and a draft with a typedef and an extern."""


def variants(rng):
    pull = rng.choice(["func_80001000", "get_cmd"])
    glob = rng.choice(["gState", "D_80002000"])
    left = [f"jal {pull}", "nop", "move $v1, $v0", "move $a0, $v1", "lui $v0, 0xD00", "sw $v0, ($a0)", f"lui $a0, %hi({glob})",
            f"lw $a0, %lo({glob})($a0)", "addiu $v1, $v1, 8", "lui $v0, 0x62E", "sw $v0, ($v1)", "lw $a0, 84($a0)",
            "addiu $v0, $v1, 8", "lw $ra, 16($sp)", "sw $a0, 4($v1)"]
    left = [l.replace("0xD00", "3328").replace("0x62E", "1582") for l in left]
    if rng.random() < .06:
        left[rng.randrange(15)] = "nop"
    rows = [[" ", l, l] for l in left]
    right = ["sw $v0, 8($v1)", "addiu $v0, $v1, 16"] if rng.random() < .92 else ["nop"]
    for r in right:
        rows.append(["r", "", r])
    while len(rows) < 18:
        rows.append([" ", "nop", "nop"])
    if rng.random() < .05:
        rows = rows[:12]
    rec, f, s = rng.choice([("Rec", "cmd", "next"), ("T", "a", "b")])
    dg = glob if rng.random() < .94 else "other"
    dp = pull if rng.random() < .94 else "other"
    typedef = f"typedef struct {{ int field_0; unsigned char pad_4[4]; int field_8; }} {rec};\n" if rng.random() < .92 else ""
    ext = f"extern void *{dg};\n" if rng.random() < .94 else ""
    body = (f"    void *{f}; void *{s};\n    {f} = {dp}();\n    (({rec}*){f})->field_0 = 0x0D000000;\n    {s} = {f} + 8;\n"
            f"    (({rec}*){f})->field_8 = 0x062E0000;\n    M2C_FIELD({s}, s32 *, 4) = (s32) M2C_FIELD({dg}, s32 *, 0x54);\n    return {s} + 8;\n")
    if rng.random() < .06:
        body += rng.choice(["    /* c */\n", "    // c\n", "    volatile int z;\n"])
    hdr = rng.choice([""] * 9 + ["int __repair_cmd;"])
    src = f"{typedef}{ext}void *fn(void)\n{{\n{body}}}\n"
    return [src, "fn" if rng.random() < .96 else "nope", hdr, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_command_record_cursor.variants": variants}
