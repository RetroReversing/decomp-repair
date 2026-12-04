"""Generators for measured_nibble_tables (tests/module_diff.py): nibble-dispatch asm rows (20..45) and a draft with M2C_UNK externs."""


def variants(rng):
    names = rng.choice([("bytes", "rec", "ta", "tb", "tc", "oa", "ob"), ("D_1", "D_2", "D_3", "D_4", "D_5", "D_6", "D_7"),
                        ("a", "a", "c", "d", "e", "f", "g")])
    b, r, ta, tb, tc, oa, ob = names
    left = [f"lui $v0, %hi({b})", f"lbu $v0, %lo({b})($v0)", "srl $v0, $a0, 4", "andi $v1, $a0, 15", "sll $v0, $v0, 1"]
    left += ["sll $v0, $v0, 1", "sll $v0, $v0, 1"]
    for s in (b, r, ta, tb, tc, oa, ob):
        left += [f"lui $at, %hi({s})", f"lh $v0, %lo({s})($at)"]
    if rng.random() < .1:
        left = [l for l in left if "srl" not in l]
    left += ["jr $ra", "nop"]
    rows = [[" ", l, l] for l in left]
    k = 2 if rng.random() < .93 else 1
    for _ in range(k):
        rows.append(["r", "", "sll $v0, $a1, 3"])
    while len(rows) < rng.choice([20, 22, 25, 30, 30, 50]):
        rows.append(["r", "", "nop"])
    if rng.random() < .05:
        rows = rows[:15]
    ext = "".join(f"extern M2C_UNK {s};\n" for s in (b, r, ta, tb, tc))
    ext += f"extern u16 {oa};\nextern u16 {ob};\n" if rng.random() < .93 else ""
    if rng.random() < .05:
        ext = ext.replace("M2C_UNK", "u8", 1)
    body = (f"    u32 up; u8 v;\n    v = *(&{b} + M2C_FIELD(&{r}, u8 *, 0));\n    up = v >> 4;\n    if ((v & 0xF) == 6) {{\n"
            f"        M2C_FIELD(&{r}, u16 *, 5) = (u16) *(&{ta} + (up * 2));\n    }} else {{\n        {oa} = *(&{tb} + (up * 2));\n    }}\n"
            f"    {ob} = *(&{tc} + ((v & 0xF) * 2));\n")
    if rng.random() < .06:
        body += rng.choice(["    /* c */\n", "    volatile int z;\n"])
    hdr = rng.choice([""] * 9 + [f"extern int {ta};"])
    src = f"{ext}void fn(void)\n{{\n{body}}}\n"
    return [src, "fn" if rng.random() < .96 else "nope", hdr, [tuple(x) for x in rows]]


FUNCTIONS = {"measured_nibble_tables.variants": variants}
