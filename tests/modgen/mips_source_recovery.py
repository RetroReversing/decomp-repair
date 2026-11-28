"""Generators for mips_source_recovery (tests/module_diff.py): spimdisasm-style assembly listings and (mark, target, own) rows."""
from . import common

REGS = ["$a0", "$a1", "$a2", "$a3", "$t0", "$t1", "$t2", "$v0", "$v1", "$s0", "$sp", "$at", "$t9", "$zero", "$ra"]
NUMS = ["0", "4", "8", "0x10", "16", "-4", "0x1C", "24", "255", "65535", "0xFF", "-0x8", "0x0", "12", "4", "8", "0x10", "255", "65535"]


def reg(rng, pool=None):
    return rng.choice(pool or REGS)


def num(rng):
    return rng.choice(NUMS) if rng.random() < .97 else rng.choice(["007", str(rng.randint(-5, 70000))])


def mem(rng, ops=("lb", "lbu", "lh", "lhu", "lw", "lwc1", "sb", "sh", "sw", "swc1", "sdc1", "ldc1")):
    return f"{rng.choice(ops)} {reg(rng)}, {num(rng)}({reg(rng, ['$a0', '$a1', '$t0', '$t1', '$sp', '$s0'])})"


def imm(rng):
    return f"{rng.choice(['sltiu', 'slti', 'addiu', 'ori', 'andi', 'xori'])} {reg(rng)}, {reg(rng)}, {num(rng)}"


def instr(rng):
    r = rng.random()
    if r < .3:
        return mem(rng)
    if r < .45:
        return imm(rng)
    return rng.choice([
        "jal func_80001000", "jal func_80002000", "nop", "jr $ra", "b .L80001234", "beqz $t0, .L80001234", "move $t0, $a0",
        "or $t1, $a1, $zero", "or $a3, $a0, $zero", "mtc1 $a1, $f12", "mtc1 $a0, $fa0", "mov.s $f0, $f12", "mov.s $f0, $fa0",
        "sll $v0, $a0, 16", "sra $v0, $v0, 16", "sll $v0, $a0, 24", "srl $v0, $v0, 24", "andi $v0, $a0, 0xFF", "andi $v0, $v0, 0xFFFF",
        "addu $v0, $v0, $a1", "addiu $sp, $sp, -0x20", "addiu $sp, $sp, 0x20", "lw $ra, 0x14($sp)", "sw $ra, 0x14($sp)",
        "sb $t1, 4($v0)", "sb $zero, 0($t0)", "lw $v0, %lo(D_80003000)($v0)", "lw $t0, %lo(D_80003004)($at)", "lw $t2, 0x8($t0)",
        "lw $a2, 0x8($a0)", "lw $t0, 0x10($t0)", "lbu $v0, 4($a1)", "lbu $v0, 4($t1)", "lw $t2, 0x8($t3)"])


def comment(rng, ins, addr):
    if rng.random() < .85:
        return f"/* {addr - 0x80001000:X} {addr:08X} {rng.randint(0, 0xFFFFFFFF):08X} */  {ins}"
    return ins


def asm(rng, n=None):
    n = rng.randint(0, 14) if n is None else n
    lines, addr = [], 0x80001000
    for _ in range(n):
        lines.append(comment(rng, instr(rng), addr))
        addr += 4
        if rng.random() < .05:
            lines.append(rng.choice([".L80001234:", "glabel func_80001000", "", "/* hello */"]))
    return "\n".join(lines) + rng.choice(["", "\n"])


def targeted_asm(rng, kind=None):
    """Assembly built from the shapes each function looks for."""
    kind = rng.randint(0, 6) if kind is None else kind
    c = lambda ins: f"/* 0 80001000 00000000 */  {ins}" if rng.random() < .995 else ins
    if kind == 0:  # tail_branch shape
        p, q = rng.choice(["$a0", "$a1", "$a2", "$t0"]), rng.choice(["$a0", "$a1", "$a2", "$a3", "$t1"])
        pre = []
        style = rng.random()
        if style < .5:
            pre += [f"or $t0, {rng.choice(['$a0', '$a1', '$a2'])}, $zero", f"or $t1, {rng.choice(['$a0', '$a1', '$a3'])}, $zero"]
        elif style < .85:
            pre += [f"sw {p}, 0x10($sp)", f"sw {q}, 0x14($sp)", "jal func_80001000", "nop", f"lw {p}, 0x10($sp)", f"lw {q}, 0x14($sp)"]
        t1, t2 = rng.choice(["$v0", "$t1"]), rng.choice(["$v1", "$t2"])
        body = [f"lw {t1}, {rng.choice(['0x4', '8', '0x4', '0x4', '-0x4'])}({p})", f"beql {t1}, $zero, .L80001234", "lw $ra, 0x14($sp)", f"sw $zero, {rng.choice(['0x8', '8'])}({p})",
                f"lw {t2}, 0x10({q})", f"ori {t2 if rng.random() < .85 else '$v0'}, {t2}, {rng.choice(['0x4', '0x8', '0', '0x10', '0x10000', '0x4'])}", f"sw {t2}, 0x10({q})"]
        end = ["lw $ra, 0x14($sp)", "addiu $sp, $sp, 0x18", "jr $ra", "nop"]
        lines = [c(x) for x in pre + body] + [c("nop"), ".L80001234:"] + [c(x) for x in end[1:]]
        if rng.random() < .5:
            lines.insert(len(lines) - 3, c(end[0]))
        return "\n".join(lines)
    if kind == 1:  # snapshot order
        body = [c("lw $v0, %lo(D_80003000)($v0)"), "nop"] + [c(rng.choice(["sb $t1, 4($v0)", "sb $zero, 0($t0)", "sb $t1, 5($v0)", "sb $zero, 1($t0)", "addu $v0, $v0, $a1", "b .L1", "jal f"] + ["sb $t1, 4($v0)"] * 3)) for _ in range(rng.randint(0, 5))]
        return "\n".join(body)
    if kind == 2:  # internal call abi
        return "\n".join([c("or $a3, $a0, $zero"), c("jal func_80001000"), c("nop"), c("jal func_80002000"), c("nop")]
                         + [c(rng.choice(["lw $t0, 4($a3)", "lw $a3, 4($sp)", "nop", "sw $t0, 8($a3)", "jal f"])) for _ in range(rng.randint(0, 3))])
    if kind == 3:  # mixed entry
        return "\n".join([c(rng.choice(["lw $t0, 0x8($a0)", "mtc1 $a1, $f12", "lw $v0, 0(" + "$a0)"])), c(rng.choice(["mov.s $f0, $f12", "mtc1 $a1, $f12", "swc1 $f12, 4($a0)"])), c(rng.choice(["jr $ra", "nop", "jal x"])),
                          c(rng.choice(["mov.s $f0, $f12", "nop"]))])
    if kind == 4:  # temporary captured
        return "\n".join([c(rng.choice(["move $t0, $a0", "or $t1, $a1, $zero", "move $t2, $a2"])), c("jal func_80001000"), c("nop"), c(rng.choice(["lw $v0, 4($t0)", "lw $v0, 4($t1)", "sw $t0, 0x10($sp)", "lw $t0, 4($sp)", "nop"])), c(rng.choice(["lw $v0, 8($t0)", "sw $t0, 0x10($sp)", "nop"]))])
    if kind == 5:  # temporary register read
        return "\n".join([c(rng.choice(["lw $v0, 0x8($t0)", "lbu $v1, 0x4($t1)", "addiu $t0, $a0, 4", "lw $t0, 0x8($t0)"])), c(rng.choice(["lw $v0, 0x8($t0)", "lbu $v1, 0x4($t1)", "sw $v0, 4($a0)"])), c(rng.choice(["b .L1", "nop", "lw $v0, 8($a0)"]))])
    return asm(rng)


def any_asm(rng):
    return targeted_asm(rng) if rng.random() < .75 else asm(rng)


def row(rng):
    mark = rng.choice([" ", ">", "<", "r", "s", "i", ">", "|", " "])
    r = rng.random()
    if r < .35:
        a = mem(rng)
        b = a if rng.random() < .3 else (a.rsplit(",", 1)[0] + ", " + num(rng) + "(" + a.split("(")[1] if rng.random() < .8 else mem(rng))
        return [mark, a, b]
    if r < .55:
        a = imm(rng)
        return [mark, a, a.rsplit(",", 1)[0] + ", " + num(rng) if rng.random() < .8 else imm(rng)]
    if r < .7:
        return [mark, rng.choice(["lw $v0, 0x8($t0)", "lbu $v1, 0x4($t1)", "sra $v0, $a0, 2", "addiu $v0, $a0, 1", "andi $v0, $a0, 3"]),
                rng.choice(["lw $v0, 0x8($a0)", "lbu $v1, 0x4($a1)", "sra $v0, $a1, 2", "andi $v0, $a1, 3", "mtc1 $a0, $f12", "mtc1 $a1, $fa0", ""])]
    if r < .9:
        return [mark, rng.choice(["nop", instr(rng)]), rng.choice(["andi $v0, $v0, 0xFF", "andi $v0, $v0, 0xFFFF", "andi $v1, $v1, 255", "sll $v0, $v0, 16", "sra $v0, $v0, 16", "sll $v0, $v0, 24",
                                                                    "srl $v0, $v0, 24", "sra $t0, $v0, 24", "sll $v0, $v1, 16", "mtc1 $a0, $f12", "mtc1 $a2, $fa0", instr(rng), ""])]
    return [mark, instr(rng), instr(rng)]


def rows(rng):
    out = [row(rng) for _ in range(rng.randint(0, 6))]
    if rng.random() < .15:
        out = [[rng.choice(["r", "s"]), "nop", "nop"] for _ in range(rng.randint(1, 3))]
    return out


def rows_matching_asm(rng):
    """Rows built to line up with the targeted assembly's loads, so private_abi's measured branch fires."""
    out = rows(rng)
    if rng.random() < .5:
        out.append([rng.choice([">", " ", "<"]), rng.choice(["lw $v0, 0x8($t0)", "lbu $v1, 0x4($t1)", "lw $v0, 0(" + "$a0)"]), rng.choice(["lw $v0, 0x8($a0)", "lbu $v1, 0x4($a1)", "lw $v0, 0($a0)"])])
    return out


def operand_changes(rng):
    return [rows(rng)]


def blocks(rng):
    lines, addr = [], 0x80001000
    for _ in range(rng.randint(0, 20)):
        ins = rng.choice(["jr $ra", "b .L80001234", "nop", "lw $t0, %lo(D_80003000)($at)", "lui $t1, %hi(D_80003004)", "jal func_80001000", "addiu $s0, $s0, 4",
                          "lw $at, 4($t3)", "sw $t0, 0($s1)", "bnez $t0, .L80001240", "jr $ra"])
        lines.append(comment(rng, ins, addr))
        addr += 4
    starts = sorted({0x80001000 + 4 * rng.randint(0, 22) for _ in range(rng.randint(0, 5))})
    if rng.random() < .5:
        starts.reverse()
    return ["\n".join(lines), starts, 0x80001000 + 4 * rng.randint(0, 24)]


def hints(rng):
    return [any_asm(rng), rows(rng)]


def tail(rng):
    return [any_asm(rng)]


def tail_shape(rng):
    return [targeted_asm(rng, 0) if rng.random() < .8 else any_asm(rng)]


def snapshot(rng):
    return [targeted_asm(rng, 1) if rng.random() < .8 else any_asm(rng)]


def narrowing(rng):
    out = []
    for _ in range(rng.randint(0, 5)):
        k = rng.randint(0, 3)
        if k == 0:
            out.append([">", "nop", rng.choice(["andi $v0, $v0, 0xFF", "andi $v0, $v1, 255", "andi $v0, $v0, 65535", "andi $v0, $v0, 3"])])
        elif k == 1:
            n = rng.choice(["16", "24", "8"])
            out.append([">", "nop", f"sll $v0, $v1, {n}"])
            out.append([rng.choice([">", ">", " "]), "nop", f"{rng.choice(['sra', 'srl'])} $v1, $v0, {n if rng.random() < .8 else '16'}"])
        else:
            out.append(row(rng))
    return [out]


def abi(rng):
    return [any_asm(rng), rows_matching_asm(rng)]


FUNCTIONS = {
    "mips_source_recovery.operand_changes": operand_changes,
    "mips_source_recovery.blocks": blocks,
    "mips_source_recovery.recovery_hints": hints,
    "mips_source_recovery.tail_branch": tail_shape,
    "mips_source_recovery.extra_narrowing": narrowing,
    "mips_source_recovery.private_abi": abi,
    "mips_source_recovery.pointer_snapshot_order": snapshot,
}
