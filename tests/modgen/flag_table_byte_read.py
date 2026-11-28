"""Generators for flag_table_byte_read.variants: word dereferences of a flag table compared with zero."""
from . import common

TYPES = ["s32", "u32", "s16", "u16", "int", "u8", "f32"]


def site(rng):
    t = rng.choice(TYPES[:5] * 4 + TYPES[5:])
    sp = rng.choice(["", " "])
    deref = f"*{sp}({t}{sp}*{sp})({rng.choice(['table + i', 'p', 'sp10 + (a * 4)', 'f(x)', 'q[1]'])})"
    k = rng.random()
    if k < .3:
        return f"if ({deref} != 0) {{ x = 1; }}"
    if k < .45:
        return f"if ({deref} == 0) {{ x = 1; }}"
    if k < .6:
        return f"while ({sp}{deref}{sp}) {{ x++; }}"
    if k < .7:
        return f"if (!{deref}) {{ x = 2; }}"
    if k < .78:
        return f"if ({deref} != 1) {{ x = 3; }}"
    if k < .84:
        return f"y = {deref} == 0;"
    if k < .9:
        return f"if ({deref} && z) {{ x = 4; }}"
    return common.c_text(rng, 6)


def source(rng):
    body = ["    " + site(rng) for _ in range(rng.randint(1, 4))]
    return "void f(void) {\n" + "\n".join(body) + "\n}\n"


def asm(rng):
    rows = []
    for _ in range(rng.randint(0, 4)):
        rows.append(rng.choice([
            "lbu $v0, 0x0($v0)", "lb $v0, 0($a1)", "lbu $v0, ($v0)", "lbu $v0, %lo(D_80001000)($v0)",
            "lw $v0, 0x0($v0)", "lb $t0, 0x0($t1)", "lbu $v1, 4($v0)", common.c_text(rng, 3)]))
    return rng.choice(["\n", "\r\n"]).join(rows)


def variants(rng):
    args = [source(rng), "f" if rng.random() < .95 else "g"]
    if rng.random() < .95:
        args.append(asm(rng))
    return args


FUNCTIONS = {"flag_table_byte_read.variants": variants}
