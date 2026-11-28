"""Generators for local_element_read_sign (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

TYPES = ["s8", "u8", "s16", "u16", "signed char", "unsigned char", "short", "unsigned short"]
OTHER = {"s8": "lbu", "u8": "lb", "s16": "lhu", "u16": "lh", "signed char": "lbu", "unsigned char": "lb", "short": "lhu", "unsigned short": "lh"}
LOADS = ["lbu", "lb", "lhu", "lh"]


def variants(rng):
    arr = rng.choice(["pos", "buf", "a"])
    body = []
    ty0 = rng.choice(TYPES)
    for i in range(rng.randint(1, 2)):
        ty = ty0 if i == 0 else rng.choice(TYPES)
        nm = arr if rng.random() < .7 else rng.choice(["other", "xs"])
        body.append(rng.choice(["", "  "]) + f"{ty}{rng.choice([' ', '  '])}{nm}{rng.choice([''] * 3 + [' '])}[{rng.choice(['2', '0x2', '3', ' 4 '])}]{rng.choice([';', ' ;'])}")
    for _ in range(rng.randint(0, 6)):
        k = rng.choice(["0", "1", "0x1", "2"])
        sp = rng.choice(["", " "])
        body.append(rng.choice([
            f"x = {arr}[{k}];", f"{arr}[{k}] = 1;", f"{arr}{sp}[{k}]++;", f"y = (u8) {arr}[{k}] << 2;", f"y = ({rng.choice(['u8', 's8', 'u16', 's16'])}){arr}[{k}];",
            f"p = &{arr}[{k}];", f"{arr}[{k}] += 3;", f"if ({arr}[{k}] == 1) {{ z = {arr}[{k}]; }}", f"q = {arr}.f[{k}];", f"--{arr}[{k}];",
            f"x = a & {arr}[{k}];", f"x = a && {arr}[{k}];", f"x = {arr}[{k}] >= 2;",
        ]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    want = OTHER[ty0]
    asm = "\n".join(rng.choice([
        f"{want if rng.random() < .8 else rng.choice(LOADS)} $t{rng.randint(0, 9)}, {rng.choice(['0x10', '8', '', '0X1f'])}($sp)", f"{want} $v0, 4($sp)", f"lw $a0, 4($sp)", f"{rng.choice(LOADS)} $v0, 0($a0)",
    ]) for _ in range(rng.randint(1, 3))) if rng.random() < .93 else ""
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name, asm]


FUNCTIONS = {"local_element_read_sign.variants": variants}
