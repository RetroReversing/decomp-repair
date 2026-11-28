"""Generators for target_pointer_record_index: the three-assignment pointer-record load and its assembly witness."""
from .wave5_l_common import wrap

NAMES = ["f", "func_80001234"]
OFFS = ["0x24", "36", "0X24", "0x4", "0", "00", "0x24", "36", "36", "0x4", "010"]


def asm(rng, off_text):
    try:
        off = int(off_text, 0)
    except ValueError:
        off = 8
    off = rng.choice([off] * 9 + [off + 4])
    o = rng.choice([str(off), hex(off), hex(off).upper().replace("X", "x")])
    lines = ["lw $v0, %s($a0)" % o, "sll $v1, $a1, %s" % rng.choice(["4", "4", "0x4", "3"]), "addu $a2, $v1, $v0", "lw $a3, %s($a2)" % rng.choice(["0"] * 6 + ["0x0", "4"])]
    if rng.random() < .1:
        lines[0] = lines[0].upper()
    if rng.random() < .04:
        lines[2] = "addu $a2, $v0, $v1"
    noise = ["nop", "addiu $sp, $sp, -8", "  /* 1 2 */  sw $a0, 0($sp)  /* c */"]
    out = []
    for l in lines:
        out.extend(rng.choice(noise) for _ in range(rng.choice([0, 0, 0, 0, 0, 1, 2])))
        out.append(rng.choice(["", "/* 00 */ ", "  "]) + l)
    if rng.random() < .04:
        out = out[::-1]
    return rng.choice(["\n", "\r\n", "\n\n"]).join(out)


def source(rng, name):
    off = rng.choice(OFFS)
    decl = rng.choice(["    void *ptr;\n"] * 5 + ["    void * ptr ;\n", "    u8 *ptr;\n"])
    body = decl + "    u8 *result;\n"
    body += "    ptr = (u8 *) arg0 + %s;\n    ptr = *(u8 **) ptr + idx * %s;\n    result = *(u8 **) ptr;\n" % (off, rng.choice(["0x10", "16"] * 4 + ["8"]))
    if rng.random() < .1:
        body += "    foo(&ptr);\n"
    if rng.random() < .1:
        body += "    bar(ptr);\n"
    if rng.random() < .08:
        body = "    volatile int v;\n" + body
    if rng.random() < .3:
        body += "    ptr = (u8 *) arg0 + 0x8;\n    ptr = *(u8 **) ptr + idx * 16;\n    result = *(u8 **) ptr;\n"
        if rng.random() < .5:
            body = body.replace("void *ptr;", "void *ptr;\n    ", 1)
    return wrap(rng, name, body, rng.choice([""] * 6 + ["typedef struct IndexedPointerRecord X;\n"]), "void", "u8 *arg0, s32 idx"), off


def make(rng):
    name = rng.choice(NAMES)
    src, off = source(rng, name if rng.random() < .96 else "other")
    flags = rng.choice([["-mgp32", "-O2"], ["-mgp32"]] * 5 + [["-O2"], []])
    header = rng.choice([""] * 6 + ["typedef volatile u8 vu8;\n", "typedef struct IndexedPointerRecord_ Y;\n", "#define u8 unsigned char\n"])
    return [src, name, asm(rng, off), flags, header]


FUNCTIONS = {"target_pointer_record_index.variants": make}
