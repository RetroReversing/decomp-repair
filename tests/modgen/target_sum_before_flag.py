"""Generators for target_sum_before_flag (tests/module_diff.py): m2c's flag-then-sum block and the assembly proving the order."""
from . import common


def variants(rng):
    flag = rng.choice(["0x37"] * 6 + ["55", "0x0", "7"] + ["010"] * (rng.random() < .1))
    dest = rng.choice(["0x24", "36", "0x28"])
    first = rng.choice(["0x1C", "28", "0x20", "0x0"])
    a = rng.choice(["0x0", "0"])
    one = "    { void *alias; { { alias = record; } } M2C_FIELD(alias, u8 *, %s) = 0U; }\n" % flag
    two = ("    { { M2C_FIELD(record, s32 *, %s) = (s32) (M2C_FIELD(player, s32 *, %s) + M2C_FIELD(M2C_FIELD(object, void **, %s), s32 *, %s)); } }\n"
           % (dest, first, a, rng.choice([a, a, "0x4"])))
    body = one + two
    if rng.random() < .15:
        body = body.replace("record", "rec2", 1)
    if rng.random() < .15:
        body += "    time = 1;\n"
    if rng.random() < .1:
        body += one + two
    src = "void f(void *record, void *player, void *object) {\n" + body + "}\n"
    fo, dv, fv = [int(x, 0) if x.lstrip("0") else 0 for x in (first, dest, flag.replace("010", "8"))]
    rows = [f"lw $v1, 0($s6) /* c */", f"lw $v0, {hex(fo)}($s2)", "lw $v1, 0($v1)", f"sb $zero, {hex(fv)}($s1)",
            "addu $v0, $v0, $v1", f"sw $v0, {hex(dv)}($s1)"]
    if rng.random() < .15:
        rows[1] = rows[1].replace("lw", "LW")
    if rng.random() < .15:
        rows[4] = rows[4].replace("$v1", "$a1")
    if rng.random() < .1:
        rows[5] = rows[5].replace("sw", "SW").replace("$s1", "$S1")
    if rng.random() < .1:
        rows.insert(3, "nop")
    if rng.random() < .1:
        rows[3] = rows[3].replace("0x", "0")
    asm = rng.choice(["\n", "\r\n"]).join(rows) + rng.choice(["\n", ""])
    if rng.random() < .1:
        asm = ""
    return [src, rng.choice(["f"] * 9 + ["zz"]), asm]


FUNCTIONS = {"target_sum_before_flag.variants": variants}
