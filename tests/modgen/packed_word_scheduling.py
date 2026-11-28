"""Generators for packed_word_scheduling (tests/module_diff.py): the packed-word store after its local, and the sll pair in the asm."""
from . import common

VALUES = ["v", "val", "temp_v0", "x"]
LHS = ["a->b", "obj.color", "p -> q.r", "D_80100000", "arg0->col"]


def store(rng, value):
    mask = rng.choice(["0xFF000000", "0xff000000U", "0xFF000000u", "0xFE000000"] if rng.random() < .15 else ["0xFF000000", "0xff000000U"])
    sp = rng.choice(["", " ", "  "])
    return f"{rng.choice(LHS)} = ((({mask} | ({value} << 8)) | ({value}{sp} << 16)) | {value});"


def source(rng):
    value = rng.choice(VALUES)
    decl = rng.choice([f"u32 {value} = arg1;", f"unsigned int {value} = arg1 & 0xFF;", f"unsigned {value} = h();", f"s32 {value} = 3;", f"volatile u32 {value} = 4;", f"u32 {value} = arg1;", f"u32 {value} = arg1;", f"u32 {value} = arg1;"])
    gap = rng.choice(["\n    ", " ", "\n", "\n    ", "\n    ", "\n    arg0 = 1;\n    "])
    body = decl + gap + store(rng, value if rng.random() < .97 else "other")
    if rng.random() < .3:
        body += "\n    " + decl.replace(value, value + "2") + "\n    " + store(rng, value + "2")
    pre = rng.choice(["", "", "#define " + value + " 3\n"]) if rng.random() < .1 else ""
    return pre + "void f(void) {\n    " + body + "\n}\n"


SHIFT_ASM = ["sll $v0, $a1, 16\nsll $v1, $a1, 8", "sll $v0, $a1, 0x10\n  sll $v1, $a1, 0x8", "sll $v0, $a1, 8\nsll $v1, $v0, 16",
             "sll $v0, $a1, 16 /* x */\nsll $v1, $a1, 0x08", "sll $v0, $a1, 16\nsll $v1, $v0, 8", "nop"]


def variants(rng):
    arch = rng.choice(["mips"] * 12 + ["arm", None])
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), arch, rng.choice(SHIFT_ASM[:3] * 3 + SHIFT_ASM), rng.choice(["", "", "#define v 1\n", "int x;"])]


FUNCTIONS = {"packed_word_scheduling.variants": variants}
