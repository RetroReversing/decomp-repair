"""Generators for guard_xor_reuse (tests/module_diff.py)."""
import random
from . import common
from .wave3_m_common import func

IDS = ["diff", "key", "v0", "a", "b", "FLAG", "tmp"]
MASKS = ["1", "2", "0x10", "0xFF", "255", "0x1", "0x10000", "0", "0x0010", "65535", "4"] + ["2", "4", "0x10"] * 4


def variants(rng):
    key, diff = rng.choice(IDS), rng.choice(IDS)
    mask = rng.choice(MASKS)
    cmp = mask if rng.random() < .85 else rng.choice(MASKS)
    sep = rng.choice([" ", "", "\n    "])
    decls = ""
    for v in {key, diff}:
        if rng.random() < .9:
            decls += rng.choice(["    s32 %s;\n", "    u32 %s;\n", "    unsigned int %s;\n", "    int %s;\n", "    f32 %s;\n"]) % v
    num2 = rng.choice(["0", "1", "5"])
    body = (decls + f"    {diff} = {key} ^ {mask};" + sep + f"if ({key} == {num2}){sep}{{{sep}x = {key} != {cmp};{sep}}}\n" + rng.choice(["", "    foo();"]))
    src = func(rng, body)
    m = int(mask, 0) if mask.isalnum() else 1
    dec = rng.choice([str(m), "0x%x" % m, "0x%04x" % m, "0X%X" % m])
    asm = rng.choice(["", "glabel x\n"]) + f"/* 0 */ xori $v0, $a0, {dec}\n" + rng.choice(["", "nop\n"]) * rng.randint(0, 3) + rng.choice(["sltu $v0, $zero, $v0\n", "sltu $v1, $zero, $v0\n", "sltu $v0, $zero, $a0\n", "jr $ra\n"])
    if rng.random() < .15:
        asm = asm.upper()
    header = rng.choice(["", "", "#define %s 1\n" % rng.choice(IDS), "int foo;"])
    arch = "mips" if rng.random() < .93 else "arm"
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [src, name, arch, asm, header]


FUNCTIONS = {"guard_xor_reuse.variants": variants}
