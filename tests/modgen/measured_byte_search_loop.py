"""Generators for measured_byte_search_loop (tests/module_diff.py): the byte search shape, its listings, and mutations."""
from .wave5_l_common import wrap

TARGET = ["lbu $v1, ($a0)", "andi $a1, $a1, 0xff", "andi $v0, $v1, 0xff", "beq $v0, $a1, .L1", "move $v0, $a0", "bnez $v1, .L2",
          "addiu $a0, $a0, 1", "j .L3", "move $v0, $zero", "lbu $v1, ($a0)", "bne $v1, $a1, .L4", "move $v0, $a0"]
CAND = ["move $v0, $a0", "lbu $a0, ($v0)", "andi $a1, $a1, 0xff", "beq $a0, $a1, .L1", "move $v1, $v0"]


def make(rng):
    name = "func_80001234" if rng.random() < .95 else "strchr"
    s, k = rng.choice([("str", "key"), ("s", "c"), ("a", "b")])
    nd, cu, rs, by = rng.choice([("var_a1", "var_a0", "var_v0", "temp_v1"), ("n", "p", "r", "b"), ("n", "p", "r", s)])
    lab = rng.choice(["loop", "block_3"])
    sp = rng.choice([" ", "\n    ", "  "])
    body = (f"    s32 {nd};{sp}u8 *{cu};{sp}u8 *{rs};{sp}u8 {by};{sp}{cu} = {s};{sp}{by} = *{cu};{sp}{nd} = {k} & 0xFF;{sp}{rs} = {cu};{sp}"
            f"if (({by} & 0xFF) != {nd}) {{{sp}{lab}:{sp}{cu} += 1;{sp}if ({by} == 0) {{ return NULL; }}{sp}{by} = *{cu};{sp}{rs} = {cu};{sp}"
            f"if ({by} == {nd}) {{ return {rs}; }}{sp}goto {lab};{sp}}}{sp}return {rs};")
    if rng.random() < .1:
        body = body.replace("goto", "goto ", 1).replace("0xFF", "0xfF")
    if rng.random() < .1:
        body = rng.choice(["/* Duplicate return node #5. Try simplifying control flow for better match */ ", "/* hand */ ", "// x\n"]) + body
    if rng.random() < .08:
        body = body.replace("temp_v1", "key").replace("var_a1", "key") if rng.random() < .5 else body + " u8 q;"
    if rng.random() < .1:
        body = body.replace("NULL", "0")
    sig_ret = "u8 *" if rng.random() < .95 else "s32 "
    src = wrap(rng, name, body, ret=sig_ret, args=f"u8 *{s}, s32 {k}")
    pre = rng.choice(["", "", f"#define {rng.choice([s, k, nd, 'zz'])} 1\n"]) if rng.random() < .2 else ""
    src = pre + src
    t, c = list(TARGET), list(CAND)
    if rng.random() < .1:
        t[rng.randrange(len(t))] = "nop"
    if rng.random() < .1:
        c.pop(rng.randrange(len(c)))
    rows, ti, ci = [], 0, 0
    ind = lambda x: rng.choice(["", "  ", "\t"]) + x.replace(" ", rng.choice([" ", "  "]), 1)
    while ti < len(t) or ci < len(c):
        l = ind(t[ti]) if ti < len(t) and rng.random() < .985 else ""
        r = ind(c[ci]) if ci < len(c) and rng.random() < .985 else ""
        ti += bool(l) or ti < len(t) and not l
        ci += bool(r) or ci < len(c) and not r
        rows.append([rng.choice([" ", "o", "i"]), l, r])
        if rng.random() < .1:
            rows.append([" ", "", ""])
    return [src, name if rng.random() < .95 else "other", "" if rng.random() < .8 else "#define zz 2", rows]


FUNCTIONS = {"measured_byte_search_loop.variants": make}
