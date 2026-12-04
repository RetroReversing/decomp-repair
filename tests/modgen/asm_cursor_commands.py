"""Generators for asm_cursor_commands (tests/module_diff.py): a command cursor's run in an m2c draft and its target assembly."""
from .common import mutate

CONSTS = [0xE7000000, 0xFB000000, 0xFC121824, 0xDF000000, 0x12345, 0x7, 0xBA001402]


def asm_for(rng, cursor, cmds, shared_tail):
    n = len(cmds)
    out = ["glabel func_80040000", f"    lui        $a1, %hi({cursor})", f"    lw         $v1, %lo({cursor})($a1)"]
    regs = ["$v0", "$t0", "$t1", "$t2", "$a2", "$a3"]
    k = 0
    stores = []
    for i, (w0, w1) in enumerate(cmds):
        r0 = regs[k % len(regs)]
        k += 1
        if w0 is not None:
            out.append(f"    lui        {r0}, ({w0:#X} >> 16)" if w0 > 0xFFFF else f"    ori        {r0}, $zero, {w0:#x}")
            reg0 = r0
        else:
            reg0 = "$zero"
        if isinstance(w1, str):
            r1 = regs[k % len(regs)]
            k += 1
            out.append(f"    lui        {r1}, %hi({w1})")
            out.append(f"    addiu      {r1}, {r1}, %lo({w1} + 0x{rng.choice([0, 0x48, 8]):X})")
            reg1 = r1
        elif w1:
            r1 = regs[k % len(regs)]
            k += 1
            out.append(f"    ori        {r1}, $zero, {w1:#x}")
            reg1 = r1
        else:
            reg1 = "$zero"
        stores.append((8 * i, reg0, reg1))
    out.append(f"    addiu      $v1, $v1, 0x{8 * n:X}" if rng.random() < .5 else f"    addiu      $a0, $v1, 0x{8 * n:X}")
    adv = "$v1" if out[-1].startswith("    addiu      $v1") else "$a0"
    out.append(f"    sw         {adv}, %lo({cursor})($a1)")
    base = "$v1" if adv == "$a0" else "$v1"
    for off, a, b in stores:
        out.append(f"    sw         {a}, 0x{off:X}({base})" if base == "$v1" and adv == "$a0" else f"    sw         {a}, 0x{off - 8 * n:X}({base})")
        out.append(f"    sw         {b}, 0x{off + 4:X}({base})" if base == "$v1" and adv == "$a0" else f"    sw         {b}, 0x{off + 4 - 8 * n:X}({base})")
    out.append("    jr         $ra")
    out.append("     nop")
    out.append("endlabel func_80040000")
    return "\n".join(out) + "\n"


def args(rng):
    n = rng.randint(1, 3)
    cmds = []
    for _ in range(n):
        w0 = rng.choice(CONSTS) if rng.random() < .92 else None
        w1 = rng.choice([0, 0, 0x10, "D_80100000"])
        cmds.append((w0, w1))
    asm_cursor = rng.choice(["gCursor"] * 3 + ["D_80090000"])
    asm = asm_for(rng, asm_cursor, cmds, False)
    # the draft: m2c's locals and a re-read cursor
    lines = ["__base_gCursor = &gCursor;", "temp_a2 = (*__base_gCursor);", f"temp_v1 = (*__base_gCursor) + {8 * n};",
             "(*__base_gCursor) = temp_v1;"]
    for i, (w0, w1) in enumerate(cmds):
        w0 = w0 if w0 is not None else 0
        lines.append(f"(*(s32 *)((char *)(temp_a2) + {8 * i})) = {w0:#X};")
        if isinstance(w1, str):
            lines.append(f"(*(void **)((char *)(temp_a2) + {8 * i + 4})) = (void *) ({w1} + 0x48);")
        else:
            lines.append(f"(*(s32 *)((char *)(temp_a2) + {8 * i + 4})) = {w1};")
    if rng.random() < .3:
        lines.insert(rng.randint(0, len(lines)), rng.choice(["flush();", "gLast = temp_a2;", "sink = temp_a2;", "D_80100000 = 0;"]))
    decls = "    void **__base_gCursor;\n    void *temp_a2;\n    void *temp_v1;\n"
    if rng.random() < .1:
        decls = decls.replace("    void *temp_a2;\n", "")
    body = "".join(f"    {l}\n" for l in lines)
    head = "extern void *gCursor;\nextern void *D_80100000;\n"
    if rng.random() < .3:
        head = head.replace("extern void *gCursor;\n", "")
    if rng.random() < .1:
        head += "extern void *gLast;\n"
    src = head + "\nvoid func_80040000(void) {\n" + decls + "\n" + body + "}\n"
    if rng.random() < .35:  # the tails form: two arms writing the same run
        arm = lambda t: ("    if (c == %d) {\n" % t) + "".join(
            f"        M2C_FIELD(gCursor, s32 *, {o}) = {v};\n" for o, v in [(0, "0xE7000000"), (4, "0")]) + "        gCursor = gCursor + 8;\n    }\n"
        src = "extern void *gCursor;\nextern s32 c;\n\nvoid func_80040000(void) {\n" + arm(1) + arm(2) + "}\n"
        asm = rng.choice([asm, asm_for(rng, "gCursor", [(0xE7000000, 0)], True) + asm_for(rng, "gCursor", [(0xE7000000, 0)], True)])
    src = mutate(rng, src, [("temp_a2", "temp_a3"), ("0xE7000000", "0xE9000000"), ("extern void *gCursor;", "extern Gfx *gCursor;")], rounds=(0, 0, 0, 1))
    header = rng.choice(["", "", "extern Gfx *gCursor;\n"])
    arch = rng.choice(["mips"] * 12 + ["ppc"])
    return [src, rng.choice(["func_80040000"] * 20 + ["nope"]), header, arch, asm if rng.random() < .96 else ""]


FUNCTIONS = {"asm_cursor_commands.variants": args}
