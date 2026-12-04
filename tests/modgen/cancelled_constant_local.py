"""Generators for cancelled_constant_local (tests/module_diff.py): the module's test source mutated so the removal fires and each
guard (constant, top level, other uses, volatile, macros, comments, leading-zero literals) declines in turn."""
from . import common

SOURCE = common.test_constants("cancelled_constant_local")["SOURCE"]
EDITS = [
    ("local - 224", "local - 223"), ("    local = 224;", "    if (value) { local = 224; }"), ("    byte = value;", "    use(local);\n    byte = value;"),
    ("u8 byte;", "volatile u8 byte;"), ("224", "0xE0"), ("local = 224", "local = 0xe0"), ("224", "0224"), ("local - 224", "local - 0"),
    ("local = 224", "local = 0"), ("byte & 0xff", "byte & 255"), ("u8 byte;", "s8 byte;"), ("u8 byte;", "int byte;"),
    ("    s32 local;", "    s32 local;\n    s32 other;"), ("    u8 byte;", "    u8 byte;\n    u8 byte2;"), ("local", "loc"),
    ("(byte & 0xff) + (local - 224)", "(byte & 0xff) + (local - 224) + 1"), ("consume((byte", "consume(/* c */ (byte"),
    ("    local = 224;", "    local = 224; // c"), ("    local = 224;\n", "    local = 224;\n    local = 224;\n"), ("case 1:", "case 1: case 2:"),
    ("    byte = value;", "    goto end;\n    byte = value;"), ("    byte = value;", "    byte = value;\nend:"), ("224", "99999999999999999999999999999999999999999"),
    ("s32 local;", "s32 local; s32 local2;"), ("(local - 224)", "(local-224)"), ("(byte & 0xff)", "( byte&0xff )"),
]
HEADERS = ["", "", "", "", "", "typedef volatile int s32;", "#define u8 volatile char", "#define local 3", "#define byte b", "#undef s32", "#define K 1"]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    out = [src, rng.choice(["f"] * 19 + ["g"])]
    return out + [rng.choice(HEADERS)] if rng.random() < .8 else out


FUNCTIONS = {"cancelled_constant_local.variants": args}
