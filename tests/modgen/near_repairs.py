"""Generators for near_repairs (tests/module_diff.py): an m2c-style function whose D_ addresses sit near the addresses its
asm reaches (lui + lw/addiu/ori), with byte padding locals, runs of stores into a local aggregate and a pad pair header."""
import random
from .wave3_m_common import func

ARCHES = ["mips"] * 8 + ["ppc", "arm", "x86", "thumb", "sh"]


def word(op, rs, rt, imm):
    return (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)


def asm_for(rng, targets):
    """MIPS listing lines `/* off pc word */ text` that make the effective addresses `targets`."""
    lines, pc, off = [], 0x80000400, 0x400
    for t in targets:
        hi, lo = (t + 0x8000) >> 16 & 0xFFFF, t & 0xFFFF
        rt = rng.choice([1, 2, 4, 5])
        op = rng.choice([35, 43, 9, 13, 32])
        ins = [word(15, 0, rt, hi if op != 13 else t >> 16 & 0xFFFF), word(op, rt, rng.choice([2, 3, rt]), lo)]
        for w in ins:
            lines.append("/* %X %08X %08X */ nop" % (off, pc, w))
            pc += 4
            off += 4
    if rng.random() < .3:
        lines.insert(rng.randint(0, len(lines)), "glabel func_80001234")
    return "\n".join(lines) + "\n"


def variants(rng):
    arch = rng.choice(ARCHES)
    base = 0x80100000 + rng.randrange(0, 0x1000) * 4
    ntargets = rng.randint(0, 3)
    targets = [base + 0x10 * k + rng.choice([0, 0x20, 0x100]) for k in range(ntargets)]
    decls, refs = "", []
    for t in targets:
        delta = rng.choice([0, 4, 8, 16, -4, -16, 17, 0x10000, -0x10000, 0x10004, 100])
        old = (t + delta) & 0xFFFFFFFF
        spelled = rng.choice(["0x%08X" % old, "0x%08x" % old, "D_%08X" % old, "D_%08X" % old, "D_%08x" % old])
        if spelled.startswith("D_"):
            kind = rng.choice(["extern s32 %s;", "extern u32 *%s;", "extern char %s[];", "extern u8 %s [ ];", "extern void  *%s;", "extern f32 %s;", ""])
            decls += (kind % spelled if "%s" in kind else "") + ("\n" if kind else "")
        refs.append(spelled)
    body = ""
    for r in refs:
        body += rng.choice(["    temp_v0 = %s;\n", "    x = *(s32 *)%s;\n", "    y = %s + 4;\n", "    foo(%s, %s);\n"]).replace("%s", r)
    if rng.random() < .5:
        for _ in range(rng.randint(1, 2)):
            nm = rng.choice(["pad", "pad10", "padding", "padding_4", "pad0"])
            body += "    %s %s[%s];\n" % (rng.choice(["char", "u8", "s8", "s32"]), nm, rng.choice(["4", "0x8", "12", " 2 "]))
            if rng.random() < .3:
                body += "    %s = 1;\n" % nm
    if rng.random() < .6:
        body += "    s32 loc;\n    Vec v;\n    Vec w;\n"
        names = rng.sample(["v.x", "v.y", "v.z", "w.a", "v.a[0]", "v.a[1]", "w.b[2]", "w.b[1]"], rng.randint(2, 5))
        for n in names:
            rhs = rng.choice(["1", "arg0", "0x10", "loc", "v.x", "f(1)", "*p", "x + y", "a->b"])
            body += "    %s = %s;\n" % (n, rhs)
            if rng.random() < .15:
                body += "    q = r;\n"
            if rng.random() < .1:
                body += "    z++;\n"
    body += rng.choice(["", "    (u8 *)ptr + 8;\n", "    x = (char *)base + 0x10;\n", "    #define X 1\n" if rng.random() < .05 else ""])
    a, b = rng.choice(["4", "0x10", "16", "8", "12", "2"]), rng.choice(["4", "0x10", "16", "8", "12", "2000"])
    pre = decls
    if rng.random() < .6:
        pre += "typedef struct {\n    %s pad%s[%s];\n    %s h;\n    %s pad%s[%s];\n    s32 v;\n} Rec;\n" % (
            rng.choice(["u8", "char", "s8"]), "0", a, rng.choice(["s16", "u16", "short"]), rng.choice(["u8", "char", "s8"]), "6", b)
        if rng.random() < .15:
            pre += rng.choice(["#pragma pack(1)\n", "union U { int a; };\n"])
    src = func(rng, body, pre=pre)
    name = "func_80001234" if rng.random() < .95 else "nothere"
    return [src, name, arch, asm_for(rng, targets) if rng.random() < .95 else ""]


FUNCTIONS = {"near_repairs.variants": variants}
