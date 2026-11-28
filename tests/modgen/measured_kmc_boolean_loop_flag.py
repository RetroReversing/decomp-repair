"""Generators for measured_kmc_boolean_loop_flag (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

FLAGS = ["done", "keep", "flag", "x"]


def rows(rng, good):
    out = []
    if good:
        right = rng.choice(["beqz $s0, .L1", "beqz $s0, 0x20", "beqz $s0, 7", "bnez $s0, .L1"])
        out.append([rng.choice(["<", ">", "|"]), rng.choice(["sltu $v0, $zero, $s0", "sltu  $v0,  $zero, $s0"]), right])
    if good:
        out.append([rng.choice(["<", ">"]), "and $v0, $s2, $v0", rng.choice(["andi $v0, $s2, 1", "andi $v0, $s2, 0x1"])])
    elif rng.random() < .5:
        out.append(["<", "and $v0, $s2, $v0", "andi $v0, $s2, 2"])
    for _ in range(rng.randint(0, 3)):
        out.append([rng.choice([" ", " ", "<"]), rng.choice(["nop", "addiu $v0, $v0, 0x10", "lw $v0, 0($s1)"]), rng.choice(["nop", "move $v0, $zero"])])
    rng.shuffle(out)
    return out


def variants(rng):
    good = rng.random() < .8
    flag, cur = rng.choice(FLAGS), rng.choice(["p", "node", "cur"])
    if rng.random() < .05:
        cur = flag
    sp = rng.choice([" ", "", "  "])
    cond = f"while ({flag}{sp}&{sp}({cur} != NULL))"
    if rng.random() < .1:
        cond = f"while ({flag} && {cur})"
    decl = rng.choice(["s32 %s;", "s32 %s;", "u8 %s;", "s32  %s ;"]) % flag
    a0, a1 = rng.choice([("0", "1"), ("1", "0"), ("1", "1")] if not good else [("0", "1"), ("1", "0")])
    body = [decl, f"s32 y;", f"{flag} = {a0};", f"{flag} = {a1};", cond + " {", f"    {cur} = {cur}->next;", "}"]
    if not good and rng.random() < .6:
        body.append(rng.choice(["volatile int q;", "goto out;", common.c_text(rng, 3), f"{flag} = {flag};"]))
    if not good and rng.random() < .5:
        body = [b for b in body if rng.random() < .96]
    src = func(rng, "\n    ".join(body))
    header = rng.choice(["", "", "", "", "", "", f"#define {flag} 1\n", f"extern int {flag};\n", "int foo;"])
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [src, name, header, rows(rng, good)]


FUNCTIONS = {"measured_kmc_boolean_loop_flag.variants": variants}
