"""Generators for stack_array_access_width (tests/module_diff.py): `*(sp140 + offset)` accesses of a byte array and the assembly."""
from .wave3_m_common import func

ARR = ["sp140", "sp20", "buf"]


def variants(rng):
    arr = rng.choice(ARR)
    lines = [f"    {rng.choice(['u8', 's8', 'char'])} {arr}[0x98];"]
    for _ in range(rng.randint(1, 4)):
        off = rng.choice(["offset", "i * 4", "(a + b)", "0x10", "f(x)"])
        e = rng.choice([f"*({arr} + {off})", f"* ({arr}+{off})", f"*({arr} + {off} + 1)", f"*( {arr} + ({off}))"])
        k = rng.random()
        if k < .35:
            lines.append(f"    {e} = v;")
        elif k < .6:
            lines.append(f"    x = {e};")
        elif k < .7:
            lines.append(f"    x = a * {e};")
        elif k < .8:
            lines.append(f"    return {e};")
        elif k < .85:
            lines.append(f"    x = a *\n    {e} == 3;")
        elif k < .9:
            lines.append(f"    x = (p) {e};")
        elif k < .95:
            lines.append(f"    x = {e} == y;")
        else:
            lines.append(f"    x = *({arr} {off});")
    if rng.random() < .3:
        lines.insert(0, f"    s32 {arr[:-1]};")
    mn = [rng.choice(["lw", "lhu", "lh", "sw", "sh", "lbu", "sb", "lwc1", "slw", ".lw", "lw$"]) for _ in range(rng.randint(0, 4))]
    asm = "\n".join(f"{m} $v0, 0x10($sp)" if rng.random() < .8 else f"/* 1 */ {m}\t$a0, 4($t0)" for m in mn)
    if rng.random() < .1:
        asm = ""
    return [func(rng, "\n".join(lines)), "func_80001234", asm]


FUNCTIONS = {"stack_array_access_width.variants": variants}
