"""Generators for register_constant_base (tests/module_diff.py): m2c drafts with summed literals, and the MIPS asm that loads the base."""
from . import common

NAMES = ["f", "func_8000C000", "draw"]
KS = [0x5C, -0x5A, 0x10, 0, 100]
OFFS = [0x28, 0x80, 0x96, -0x10, 4]


def asm(rng, ks=None, offs=None):
    ks = ks or rng.sample(KS, rng.randint(1, 3))
    offs = offs or rng.sample(OFFS, rng.randint(1, 3))
    regs = rng.sample(["$s6", "$s5", "$s0", "$fp", "$s8", "$s1"], 2)
    lines = []
    for c in ks:
        r = regs[0] if rng.random() < .95 else regs[1]
        form = rng.choice(["addiu {r}, $zero, {c}", "addiu {r}, $zero, {h}", "ori {r}, $zero, {h}", "li {r}, {c}", "daddiu {r}, $zero, {c}", "li {r}, {h}"])
        lines.append(form.format(r=r, c=c, h=hex(c) if c >= 0 else "-" + hex(-c)))
        for o in offs:
            if rng.random() < .8:
                lines.append(rng.choice(["addiu $a1, {r}, {o}", "addiu $v0, {r}, {h}", "addiu $a2, {r}, {o}"]).format(
                    r=regs[0] if rng.random() < .95 else regs[1], o=o, h=hex(o) if o >= 0 else "-" + hex(-o)))
    if rng.random() < .1:
        lines.append(rng.choice(["lw {r}, 0x10($sp)", "sw {r}, 0x10($sp)", "move {r}, $a0", "beqz {r}, .L1", "j {r}", "mtc1 {r}, $f2", "lui {r}, 0x8000", "sll {r}, {r}, 2"]).format(r=regs[0]))
    if rng.random() < .04:
        lines.append(rng.choice(["addiu $s6, $zero, 010", "addiu $s6, $zero, 0x", "li $s6, zzz", "nop", "jr $ra", ""]))
    out = []
    for i, l in enumerate(lines):
        out.append("/* %X 8000%04X 00000000 */  %s%s" % (i * 4, i * 4, l, rng.choice(["", "", " # c", " /* x */"])))
    sep = rng.choice(["\n", "\r\n", "\n"])
    return sep.join(out)


def lit(rng, ks, offs):
    v = rng.choice(ks) + rng.choice(offs) if rng.random() < .8 else rng.choice([rng.choice(ks), rng.choice(offs), rng.randint(-5, 300)])
    return rng.choice([str(v), hex(v) if v >= 0 else "-" + hex(-v), str(v), "(%d)" % v])


def stmt(rng, depth, ks, offs):
    r = rng.random()
    L = lambda: lit(rng, ks, offs)
    if r < .3:
        return f"draw(a, {L()}, {L()});"
    if r < .42:
        return f"y = (f32) {L()};"
    if r < .56:
        return rng.choice([f"obj->x = {L()};", f"*(s32 *) p = {L()};", f"D_80001000 = {L()};", f"sp10 = {L()};", f"tbl[i] = {L()};", f"loc = {L()};"])
    if r < .62:
        return f"x = {L()} + a;"
    if r < .66:
        return f"i = {rng.choice([0, 1, 5])};"
    if r < .68:
        return "return;"
    if depth < 2:
        body = " ".join(stmt(rng, depth + 1, ks, offs) for _ in range(rng.randint(1, 3)))
        hdr = rng.choice(["if (a > 0)", "for (i = 0; i < 4; i++)", "while (a)", "if (b)", "do"])
        tail = " while (a);" if hdr == "do" else ""
        s = f"{hdr} {{ {body} }}{tail}"
        if hdr.startswith("if") and rng.random() < .4:
            s += " else { " + " ".join(stmt(rng, depth + 1, ks, offs) for _ in range(rng.randint(1, 2))) + " }"
        return s
    return "use(a);"


def args(rng):
    name = rng.choice(NAMES)
    ks = rng.sample(KS, rng.randint(1, 3))
    offs = rng.sample(OFFS, rng.randint(1, 3))
    decls = rng.choice(["    s32 i;\n    s32 x;\n    f32 y;\n", "    s32 x;\n", "", "    s32 i = 0;\n    f32 y;\n    s32 *p;\n"])
    body = "\n".join("    " + stmt(rng, 0, ks, offs) for _ in range(rng.randint(3, 8)))
    src = f"extern s32 D_80001000;\nvoid {name}(s32 a, s32 b) {{\n{decls}\n{body}\n}}\n"
    if rng.random() < .03:
        src = common.c_text(rng, 20)
    return [src, name if rng.random() < .95 else "other", asm(rng, ks, offs) if rng.random() < .97 else ""]


FUNCTIONS = {
    "register_constant_base.variants": args,
    "register_constant_base.register_constants": lambda rng: [asm(rng)],
}
