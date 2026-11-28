"""Generators for word_global_narrow_read (tests/module_diff.py): word globals read through narrow casts."""
from .wave3_m_common import func

SYMS = ["D_800FDB9C", "gCmd", "tbl", "x1"]
TYPES = ["u32", "s32", "unsigned int", "int", "unsigned", "unsigned  long", "signed int", "u16", "float"]
CASTS = ["u16", "s16", "unsigned short", "short", "signed  short", "u8", "s8", "unsigned char", "char", "signed char", "u32"]


def variants(rng):
    syms = rng.sample(SYMS, rng.randint(1, 3))
    asm = []
    for s in syms:
        for _ in range(rng.randint(0, 2)):
            ins = rng.choice(["lhu", "lh", "lbu", "lb", "lw", "lhu"])
            asm.append(f"{ins} $v0, %lo({rng.choice(['', ' '])}{s}{rng.choice(['', ' '])})($v0)")
    decls = []
    body = []
    for s in syms:
        if rng.random() < .9:
            decls.append(f"{rng.choice(['extern ', 'extern volatile ', '', 'volatile '])}{rng.choice(TYPES)} {s};")
        for _ in range(rng.randint(1, 4)):
            c = rng.choice(CASTS)
            tail = rng.choice(["", "", "", "[2]", ".x", " ->y", " (1)", " + 1", ";"])
            body.append(f"v += ({c}){rng.choice(['', ' '])}{s}{tail};")
    src = "\n".join(decls) + "\n" + func(rng, "\n    ".join(body))
    return [src, "func_80001234" if rng.random() < .95 else "nope", "\n".join(asm) if rng.random() < .95 else ""]


FUNCTIONS = {"word_global_narrow_read.variants": variants}
