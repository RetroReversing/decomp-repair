"""Generators for raw_address_repairs: a MIPS function using D_xxxxxxxx symbols and raw 0x8... literals, and the annotated
words of a target that reaches the same addresses a high half (65536) away."""
import random

NAMES = ["f", "func_80001234"]


def word(op, rs, rt, imm):
    return (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xffff)


def asm_for(targets, rng, pad=True):
    rows, pc = [], 0x80001000
    for t in targets:
        lo = t & 0xffff
        hi = (t >> 16) + (1 if lo >= 0x8000 else 0)
        for w in (word(15, 0, 2, hi & 0xffff), word(35, 2, 3, lo)):
            rows.append("/* %X %X %08X */ x" % (pc - 0x80000000, pc, w))
            pc += 4
        if rng.random() < .3:
            pc += 8  # a gap ends the chunk
        if rng.random() < .2:
            rows.append("/* %X %X %08X */ nop" % (pc - 0x80000000, pc, 0))
            pc += 4
    return "\n".join(rows) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    n = rng.randint(1, 4)
    targets = [rng.choice([0x80120000, 0x801C0000, 0x80350000, 0xA4000000, 0x80000000]) + rng.randrange(0x10000) // 4 * 4 for _ in range(n)]
    decls, body = [], []
    for k, t in enumerate(targets):
        other = t - 65536 if rng.random() < .7 else t + 65536
        if rng.random() < .1:
            other = t  # already matches: no edit
        kind = rng.choice(["lit", "lit", "scalar", "arr", "arr0"])
        sym = "D_%08X" % ((other & 0xffffffff) - (rng.choice([0, 0, 4, 0x10]) if kind.startswith("arr") else 0))
        if kind == "lit":
            suffix = rng.choice(["", "U", "u", "UL"])
            body.append("    x += *(s32 *)0x%08X%s;" % (other & 0xffffffff, suffix))
        elif kind == "scalar":
            ty = rng.choice(["s32", "u16", "volatile u8", "int", "unsigned short", "float"])
            decls.append("extern %s %s;" % (ty, sym))
            body.append("    x += %s;" % sym)
            if rng.random() < .1:
                body.append("    %s %s;" % (ty.split()[-1], sym))
        else:
            ty = rng.choice(["u8", "char", "unsigned char", "s8", "s32"])
            decls.append("extern %s %s[];" % (ty, sym))
            base = int(sym[2:], 16)
            off = (other & 0xffffffff) - base
            body.append("    x += %s[%d];" % (sym, 0) if rng.random() < .2 else "    x += (s32)(%s %s 0x%x);" % (sym, "+" if off >= 0 else "-", abs(off)))
    header = "\n".join(decls) + "\n"
    if rng.random() < .1:
        header += "#define M(a) (a)\n"
        body.append("    x += M(1);")
    src = "void %s(void) {\n    s32 x;\n%s\n}\n" % (name, "\n".join(body))
    if rng.random() < .3:
        src = header + src
        header = ""
    return [src, name if rng.random() < .95 else "zz", rng.choice(["mips"] * 12 + ["arm", None]), asm_for(targets, rng) if rng.random() > .05 else "", header]


FUNCTIONS = {"raw_address_repairs.variants": args}
