"""Generators for ordered_halfword_updates (tests/module_diff.py): the 20-instruction word-snapshot target with `/* addr word */`
listing comments, and its m2c draft. `resolve` travels as a `{symbol: address}` table plus a flag saying a callable was given."""
from decomprepair import ordered_halfword_updates as module

BASES = {"sBaseA": 0x800D2000, "sBaseB": 0x800D2100, "sBaseC": 0x801F8000, "sBaseD": 0x800D7FF0}


def _word_pair(address, reg):
    hi = ((address + 0x8000) >> 16) & 0xFFFF
    disp = address - (hi << 16)
    return (0x3C01 << 16) | hi, (41 << 26) | (1 << 21) | (reg << 16) | (disp & 0xFFFF)


def case(rng):
    names = rng.sample(sorted(BASES), 4)
    loads = rng.sample(range(0, 64, 4), 4)
    lit = rng.choice([0x25, 7, 100, 0x7F])
    slots = []
    used = set()
    for i in range(7):
        n = rng.choice(names)
        off = rng.randrange(0, 0x40, 2)
        while (n, off) in used:
            off = rng.randrange(0, 0x40, 2)
        used.add((n, off))
        slots.append((n, off))
    regs = ["$v0", "$v0", "$v0", "$v0", "$v1", "$v0", "$v0", "$v1", "$v0", "$zero", "$zero", "$v0"]
    rt = {"$v0": 2, "$v1": 3, "$zero": 0}
    # (kind, slot, register) as in the module's SCHEDULE
    sched = [("load", 0), ("store", 0), ("load", 1), ("store", 1), ("load", 2), ("literal", 2), ("store", 3), ("store", 2),
             ("load", 3), ("store", 4), ("store", 5), ("return", 6)]
    lines = []
    words = []
    for (kind, slot), reg in zip(sched, regs):
        if kind == "load":
            lines.append(f"lw {reg}, {hex(loads[slot])}($a0)" if rng.random() < .8 else f"lw {reg}, {loads[slot]}($a0)")
            words.append(0x8C820000)
        elif kind == "literal":
            lines.append(f"addiu {reg}, $zero, {lit}")
            words.append(0x24020000)
        else:
            n, off = slots[slot]
            address = BASES[n] + off
            hi, lo = _word_pair(address, rt[reg])
            lines.append(f"lui $at, %hi({n} + {off})")
            words.append(hi)
            if kind == "return":
                lines.append("jr $ra")
                words.append(0x03E00008)
            lines.append(f"sh {reg}, %lo({n} + {off})($at)")
            words.append(lo)
    # statements of the draft, keyed by the address each stores to
    values = {0: ("load", loads[0]), 1: ("load", loads[1]), 2: ("load", loads[2]), 3: ("literal", lit), 4: ("literal", 0),
              5: ("literal", 0), 6: ("load", loads[3])}
    arg = rng.choice(["arg0", "obj"])
    stmts = []
    for slot in range(7):
        n, off = slots[slot]
        kind, v = values[slot]
        rhs = f"(s16) M2C_FIELD({arg}, s32 *, {hex(v)})" if kind == "load" else rng.choice([hex(v), str(v)])
        stmts.append(f"    M2C_FIELD(&{n}, s16 *, {hex(off)}) = {rhs};")
    rng.shuffle(stmts)
    if rng.random() < .05:
        stmts.pop()
    if rng.random() < .05:
        stmts.append("    wait();")
    # perturb a few things so the checks that reject are reached
    asm_lines = []
    for ln, w in zip(lines, words):
        if rng.random() < .01:
            w ^= rng.choice([0x10000, 0x4000000, 0x200000, 1 << 16])
        asm_lines.append(f"/* {len(asm_lines):X} 80000000 {w:08X} */ {ln}" if rng.random() < .96 else ln)
    if rng.random() < .03:
        asm_lines = asm_lines + ["nop"]
    asm = "glabel f\n" + "\n".join(asm_lines) + "\nendlabel f\n"
    if rng.random() < .05:
        asm = asm.replace("sh ", "sw ", 1)
    sig = f"void f(void *{arg})" if rng.random() < .96 else f"void f(s32 {arg})"
    source = sig + " {\n" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .05:
        source = "int D_800D2000;\n" + source
    header = rng.choice(["", "", "", "extern s32 q;\n", "s32 __repair_snapshot9;", "extern s16 D_800D2000;"])
    table = dict(BASES)
    for slot in range(7):
        n, off = slots[slot]
        a = BASES[n] + off
        if rng.random() < .97:
            table[f"D_{a:08X}"] = a
        elif rng.random() < .5:
            table[f"D_{a:08X}"] = a + 2
    if rng.random() < .03:
        table.pop(rng.choice(names), None)
    return source, asm, table, header


def rewrite_args(rng):
    source, asm, table, header = case(rng)
    return [source, rng.choice(["f"] * 20 + ["g"]), asm, header, table, rng.random() < .93]


def applies_args(rng):
    return [case(rng)[1]]


def py_rewrite(source, name, asm, header, table, flag):
    return module.rewrite(source, name, asm, header, table.get if flag else None)


FUNCTIONS = {"ordered_halfword_updates.rewrite": rewrite_args, "ordered_halfword_updates.applies": applies_args}
WRAPPERS = {"ordered_halfword_updates.rewrite": py_rewrite}
