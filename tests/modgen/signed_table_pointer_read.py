"""Generators for signed_table_pointer_read: retype reads through a stable table pointer."""
from . import common

NAMES = ["func_80001000", "read_table", "f"]
BASE_HDR = "typedef unsigned char u8;\ntypedef signed char s8;\n"


def source(rng, name):
    lines = []
    if rng.random() < 0.35:
        lines.append("extern char table[];")
    elif rng.random() < 0.7:
        lines.append("extern unsigned char table[];")
    else:
        lines.append("extern u8 table[];")
    if rng.random() < 0.04:
        lines.append("#define table OTHER")
    sig_extra = ", char *table" if rng.random() < 0.04 else ""
    lines.append(f"int {name}(int i{sig_extra}) {{")
    ptr_ty = rng.choice(["u8", "s8"])
    lines.append(f"    {ptr_ty} *p0;")
    if rng.random() < 0.05:
        lines.append("    { int p0; p0 = 0; }")
    if rng.random() < 0.06:
        lines.append("    if (i) p0 = table;")
    elif rng.random() < 0.06:
        lines.append("    { p0 = table; }")
    else:
        lines.append("    p0 = table;")
    if rng.random() < 0.04:
        lines.append("    escape(&p0);")
    if rng.random() < 0.04:
        lines.append("    goto skip0; skip0:")
    n_reads = rng.randint(1, 7)
    for j in range(n_reads):
        r = rng.random()
        if r < 0.85:
            lines.append(f"    i += *(p0 + idx{j});")
        elif r < 0.89:
            lines.append(f"    return *(p0 + idx{j});")
        elif r < 0.92:
            lines.append(f"    *(p0 + idx{j}) = 2;")
        elif r < 0.95:
            lines.append(f"    (*(p0 + idx{j}))++;")
        elif r < 0.98:
            lines.append(f"    i += sizeof(*(p0 + idx{j}));")
        else:
            lines.append(f"    i += x * (p0 + idx{j});")
    if rng.random() < 0.04:
        lines.append(rng.choice(['    __asm__("");', "    volatile int z;"]))
    if rng.random() < 0.08:
        lines.append("    " + common.c_text(rng, 2).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def asm(rng):
    op = rng.choice(["lb", "lbu", "lb", "lbu", "lh"])
    r = rng.random()
    if r < 0.55:
        return f"    {op} $v0, %lo(table)($at)\n"
    if r < 0.85:
        return f"    addiu $a0, $a0, %lo(table)\n    addu $a1, $a0, $v1\n    {op} $v0, 0($a1)\n    {op} $v1, %lo(table)($at)\n"
    if r < 0.94:
        return "    lb $v0, %lo(table)($at)\n    lbu $v1, %lo(table)($at)\n"
    return ""


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    a = [source(rng, fn), name]
    r = rng.random()
    if r < 0.06:
        return a
    a.append(rng.choice([asm(rng), asm(rng), asm(rng), None, ""]))
    if r < 0.14:
        return a
    hdr = rng.choice([BASE_HDR, BASE_HDR, BASE_HDR, BASE_HDR + "\n#include_next <x.h>", BASE_HDR + "\n#define SAVE(x) x", "", None])
    a.append(hdr)
    if r < 0.45:
        return a
    fl = rng.choice([["-O1"], ["-O1"], ["-DX=1"], ["@rsp"], ["-O2", None], [None, "-O1"], "@", "O2", None])
    a.append(fl)
    return a


FUNCTIONS = {"signed_table_pointer_read.variants": args}
