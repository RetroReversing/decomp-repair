"""Generators for kmc_cartridge_io (tests/module_diff.py): the read and DMA target assembly of the module (addresses spelled in hex and
decimal, mutated), the m2c drafts for both (with the diagnostic strings inlined or as addresses), and a symbol table standing in
for `resolve` (WRAPPERS: `table.get`)."""
import random

from . import common
from decomprepair import kmc_cartridge_io as module

READ_ASM = """glabel f
addiu $sp, $sp, -32
sw $s1, 20($sp)
addu $s1, $a0, $zero
sw $s0, 16($sp)
addu $s0, $a1, $zero
bnez $s0, {checked}
sw $ra, 24($sp)
lui $a0, %hi({file})
addiu $a0, $a0, %lo({file})
lui $a1, %hi({message})
addiu $a1, $a1, %lo({message})
jal {call}
addiu $a2, $zero, {line}
{checked}:
lui $v0, ({status} >> 16)
ori $v0, $v0, ({status} & 65535)
lw $v0, 0($v0)
andi $v0, $v0, {busy}
beqz $v0, {ready}
lui $v1, ({status} >> 16)
ori $v1, $v1, ({status} & {low})
{poll}:
lw $v0, 0($v1)
andi $v0, $v0, {busy}
bnez $v0, {poll}
nop
{ready}:
lui $v0, %hi({base})
lw $v0, %lo({base})($v0)
lui $v1, %hi({segment})
or $v0, $v0, $s1
or $v0, $v0, $v1
lw $v0, %lo({segment})($v0)
sw $v0, 0($s0)
addu $v0, $zero, $zero
lw $ra, 24($sp)
lw $s1, 20($sp)
lw $s0, 16($sp)
jr $ra
addiu $sp, $sp, 32
endlabel f"""

DMA_ASM = """glabel f
addiu $sp, $sp, -32
sw $s0, 16($sp)
addu $s0, $a0, $zero
sw $s1, 20($sp)
addu $s1, $a1, $zero
lui $v0, ({status} >> 16)
ori $v0, $v0, ({status} & 65535)
sw $ra, 28($sp)
sw $s2, 24($sp)
lw $v0, 0($v0)
addu $a0, $a2, $zero
andi $v0, $v0, {busy}
beqz $v0, {ready}
addu $s2, $a3, $zero
lui $v1, ({status} >> 16)
ori $v1, $v1, ({status} & {low})
{poll}:
lw $v0, 0($v1)
andi $v0, $v0, {busy}
bnez $v0, {poll}
nop
{ready}:
jal {call}
nop
lui $a2, ({offset} >> 16)
ori $a2, $a2, ({offset} & 65535)
lui $a1, ({mask} >> 16)
lui $v1, %hi({base})
lw $v1, %lo({base})($v1)
ori $a1, $a1, ({mask} & 65535)
lui $a0, %hi({dest})
sw $v0, %lo({dest})($a0)
or $v1, $v1, $s1
and $v1, $v1, $a1
sw $v1, 0($a2)
beqz $s0, {write_case}
addiu $v0, $zero, 1
beq $s0, $v0, {read_case}
lui $v1, ({read} >> 16)
j {exit}
addiu $v0, $zero, -1
{write_case}:
lui $v1, ({write} >> 16)
j {commit}
ori $v1, $v1, ({write} & 65535)
{read_case}:
ori $v1, $v1, ({read} & 65535)
{commit}:
addiu $v0, $s2, -1
sw $v0, 0($v1)
addu $v0, $zero, $zero
{exit}:
lw $ra, 28($sp)
lw $s2, 24($sp)
lw $s1, 20($sp)
lw $s0, 16($sp)
jr $ra
addiu $sp, $sp, 32
endlabel f"""

READ_SRC = ("s32 f(s32 addr, s32 *out) {{\n    if (out == NULL) {{ {callsite} }}\n    if (*(s32 *){status} & {busy}) {{ do {{ }} while (*(void *){status} & {busy}); }}\n"
            "    *out = *({base} | addr | (s32) &{segment});\n    return 0;\n}}\n")
DMA_SRC = ("s32 f(s32 dir, s32 off, {addrt} addr, s32 len) {{\n    s32 *reg;\n    if (*(s32 *){status} & {busy}) {{ do {{ }} while (*(void *){status} & {busy}); }}\n"
           "    {dest} = {call}(addr);\n    *(s32 *){offset} = ({base} | off) & {mask};\n    switch (dir) {{\n    case 0:\n        reg = (s32 *){write};\n    {join}:\n        *reg = len - 1;\n        return 0;\n"
           "    case 1:\n        reg = (s32 *){read};\n        goto {join};\n    default:\n        return -1;\n    }}\n}}\n")


def case(rng):
    is_read = rng.random() < .5
    status = 0xA4600010 if rng.random() < .93 else 0xA4600014
    busy = rng.choice([1, 1, 2, 4, 65535, 65536, 0] if rng.random() < .1 else [1, 2, 4, 8])
    hexmode = rng.random() < .6
    f = lambda v: hex(v) if hexmode else str(v)
    syms = rng.sample(["D_1", "D_2", "D_3", "D_4", "D_5", "D_6"], 4)
    labels = dict(checked=".L1", ready=".L2", poll=".L3", write_case=".L4", read_case=".L5", exit=".L6", commit=".L7")
    if rng.random() < .05:
        labels["poll"] = labels["ready"]
    fields = dict(status=f(status), busy=busy, low=rng.choice([65535, 65535, 65535, "0xFFFF"]), call="func_80001000", line=rng.choice([12, 345]),
                  file=syms[0], message=syms[1], base=syms[2], segment=syms[3], dest=syms[0], **labels)
    dma_vals = dict(offset=f(0xA4600004 if rng.random() < .95 else 0xA4600005), read=f(0xA4600008), write=f(0xA460000C), mask=f(rng.choice([0xFFFFFF, 0x3FFFFF])))
    asm = READ_ASM.format(**fields) if is_read else DMA_ASM.format(**fields, **dma_vals)
    if rng.random() < .1:
        asm = common.mutate(rng, asm, [("sw $s0, 16", "sw $s0, 20"), ("andi $v0, $v0, ", "andi $v1, $v0, "), ("nop\n", ""), ("$s2, -1", "$s2, -2"), ("addiu $sp, $sp, -32", "addiu $sp, $sp, -40"), ("jal", "j"), ("lw $v0, 0($v1)", "lw $v0, 4($v1)")], rounds=(1,))
    if rng.random() < .03:
        asm = asm.replace("0xA460", "0xA470")
    if is_read:
        callsite = rng.choice([f"{fields['call']}(&{syms[0]}, &{syms[1]}, {fields['line']});"] * 3 + [f'{fields["call"]}("src/file.c", "bad \\"arg\\"", {fields["line"]});'])
        src = READ_SRC.format(callsite=callsite, status=f(status), busy=f(busy), base=syms[2], segment=syms[3])
    else:
        src = DMA_SRC.format(addrt=rng.choice(["M2C_UNK", "void *", "s32"]), status=f(status), busy=f(busy), dest=syms[0], call="func_80001000", offset=dma_vals["offset"], base=syms[2],
                             mask=dma_vals["mask"], write=dma_vals["write"], read=dma_vals["read"], join=rng.choice(["block_3", "label"]))
    if rng.random() < .1:
        src = common.mutate(rng, src, [("void *)", "s32 *)"), ("return 0;", "return 1;"), (" | ", " + "), ("== NULL", "!= NULL"), ("case 0", "case 2"), ("s32 f", "u32 f"), ("& 0x", "& 0x1")], rounds=(1,))
    pre = rng.choice(["", f"extern s32 {syms[0]};\n", f"extern s32 {syms[0]};\nextern s32 {syms[1]};\n", f"extern M2C_UNK {syms[1]};\n"])
    src = pre + src
    table = {syms[3]: 0xA0000000 if rng.random() < .93 else 0x80000000, syms[0]: 0xA4600000 if rng.random() < .85 or is_read else 0xA4600004, syms[1]: rng.choice([0x80010000, 0x80010010])}
    if rng.random() < .1:
        table.pop(syms[1], None)
    return src, "f" if rng.random() < .97 else "g", asm, rng.choice(["", "", "", "extern s32 other;"]), table, rng.random() < .93


def applies_args(rng):
    return [case(rng)[2] if rng.random() < .97 else ""]


def py_rewrite(source, name, asm, header, table, flag):
    return module.rewrite(source, name, asm, header, table.get if flag else None)


FUNCTIONS = {"kmc_cartridge_io.rewrite": case, "kmc_cartridge_io.applies": applies_args}
WRAPPERS = {"kmc_cartridge_io.rewrite": py_rewrite}
