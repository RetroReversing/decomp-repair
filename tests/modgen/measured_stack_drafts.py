"""Generators for measured_stack_drafts: the module's own test shapes (outgoing packet, relocated packet, incoming reply, frame index) plus
the sources and assembly of its sibling drafts' generators (channel status, message frame, request, inode, packet write, fixed code), so
`applies` and `rewrite` reach every branch. `resolve` travels as a `{symbol: address}` table and a flag saying a callable was given."""
import random

from decomprepair import measured_stack_drafts as module

from . import (channel_status_drafts, common, fixed_code_stack, message_frame_drafts, packet_write_stack, stack_io_drafts)


def copy_asm(load_base, store_base, words):
    lines = ['addiu $sp, $sp, -16']
    for prefix, base in [('l', load_base), ('s', store_base)]:
        for i in range(words):
            lines.extend((f'{prefix}wl $v{i}, {i*4}({base})', f'{prefix}wr $v{i}, {i*4+3}({base})'))
    return '\n'.join(lines)


PACKET = '''
extern s8 destination;
extern s32 ready;
void f(s8 page) {
    s8 sp0;
    s8 sp1;
    s8 sp2;
    s8 sp3;
    s32 counter;
    s8 *dst;
    dst = &destination;
    counter = 3;
    ready = 2;
    sp0 = 14;
    sp1 = 21;
    sp2 = 29;
    sp3 = page;
    do {
        *dst = 0;
        counter -= 1;
        dst += 1;
    } while (counter >= 0);
    M2C_FIELD(dst, s8 *, 0) = M2C_UNALIGNED32(sp0);
    M2C_FIELD(dst, M2C_UNK *, 4) = M2C_UNALIGNED32(sp4);
    M2C_FIELD(dst, M2C_UNK *, 8) = M2C_UNALIGNED32(sp8);
    M2C_FIELD(dst, s8 *, 0xC) = 0xF1;
}
'''
PAYLOAD = PACKET.replace('s8 page)', 's8 page, u8 *payload)').replace(
    '    dst =', '    u8 sp4;\n    M2C_UNK spC;\n    u8 *read;\n    u8 *write;\n    read = payload;\n    dst =', 1
).replace('    counter = 3;', '    write = &sp4;').replace(
    '    sp3 = page;', '    sp3 = page;\n    do { *write = *read; write += 1; read += 1; } '
                     'while ((s32) write < (s32) &spC);\n    counter = 3;')
PACKET_ASM = copy_asm('$sp', '$a2', 3)

SLOTS = list(range(0, 24, 4))
WORDS = ('extern M2C_UNK table;\ns32 f(s32 index) {\n' + ''.join(f'    s32 sp{x:X};\n' for x in SLOTS)
         + ''.join(f'    sp{x:X} = M2C_FIELD(&table, s32 *, {x});\n' for x in SLOTS) + 'return *((index * 4) + sp);\n}')
WORDS_ASM = 'addiu $sp, $sp, -24\n'
for group in (SLOTS[:3], SLOTS[3:]):
    WORDS_ASM += ''.join(f'lw $t{i}, {x}($a2)\n' for i, x in enumerate(group))
    WORDS_ASM += ''.join(f'sw $t{i}, {x}($sp)\n' for i, x in enumerate(group))
WORDS_ASM += '\nsll $a0, $a0, 2\naddu $a0, $a0, $sp\nlw $v0, 0($a0)'

REPLY_ASM = copy_asm('$t0', '$sp', 2) + '''
lbu $v0, 2($sp)
lbu $v0, 4($sp)
lbu $v0, 5($sp)
lbu $v0, 6($sp)
addiu $t0, $t0, 8
addiu $sp, $sp, 16
'''
REPLY = '''
extern M2C_UNK replies;
extern u8 count;
void f(s8 *result, s16 *arg) {
    M2C_UNK sp0;
    u8 sp4;
    M2C_UNK *src;
    s16 *out;
    s32 i;
    s8 flags;
    u32 status;
    void *bytes;
    out = arg;
    flags = 0;
    src = &replies;
    i = 0;
    if ((s32) count > 0) {
        bytes = arg + 2;
        do {
            sp0 = M2C_UNALIGNED32(M2C_FIELD(src, M2C_UNK *, 0));
            sp4 = M2C_UNALIGNED32(M2C_FIELD(src, M2C_UNK *, 4));
            status = (u32) (sp2 & 0x30) >> 2;
            M2C_FIELD(bytes, s8 *, 1) = (s8) status;
            if (status == 0) {
                *out = sp4 | (sp5 << 8);
                flags |= 1 << i;
                M2C_FIELD(bytes, u8 *, 0) = sp6;
            }
            i += 1;
            src += 8;
            bytes += 4;
            out += 4;
        } while (i < (s32) count);
    }
    *result = flags;
}
'''
FIELD = 'M2C_FIELD(&state, u8 *, 64)'
RELOC_REPLY = REPLY.replace('extern u8 count;', 'extern M2C_UNK state;').replace(
    'M2C_UNK *src;', 'void *src;').replace('src = &replies;', 'src = &replies + 12;').replace('(s32) count', f'(s32) {FIELD}')
LOAD = '\nlui $v0, %hi(state + 64)\nlbu $v0, %lo(state + 64)($v0)\n'
CURSOR = '\nlui $t0, %hi(replies + 12)\naddiu $t0, $t0, %lo(replies + 12)\n'
RELOC_ASM = LOAD + CURSOR + REPLY_ASM + LOAD

RELOC = PACKET.replace('extern s8 destination;', 'extern M2C_UNK destination;').replace(
    's8 page)', 's8 page, u8 *payload)').replace(
    '    dst = &destination;\n    counter = 3;\n    ready = 2;',
    '    u8 sp4;\n    M2C_UNK spC;\n    u8 *read;\n    u8 *write;\n'
    '    read = payload;\n    dst = &destination + 12;\n    write = &sp4;\n'
    '    M2C_FIELD(&destination, s32 *, 80) = 1;'
).replace('    sp3 = page;', '    sp3 = page;\n    do { *write = *read; write += 1; read += 1; } '
          'while ((s32) write < (s32) &spC);\n    counter = 3;')
RELOC_PACKET_ASM = '''addiu $a2, $a2, %lo(destination + 12)
sw $v0, %lo(destination + 80)($at)
addiu $v0, $zero, 14
sb $v0, 0($sp)
addiu $v0, $zero, 21
sb $v0, 1($sp)
addiu $v0, $zero, 29
sb $v0, 2($sp)
sb $a0, 3($sp)
addiu $v1, $sp, 4
addiu $a3, $sp, 12
lbu $v0, 0($a1)
sb $v0, 0($v1)
''' + copy_asm('$sp', '$a2', 3) + '''
addiu $v0, $zero, 241
sb $v0, 12($a2)
'''
# the same relocated packet without a payload
RELOC_PLAIN = PACKET.replace('extern s8 destination;', 'extern M2C_UNK destination;').replace(
    '    dst = &destination;\n    counter = 3;\n    ready = 2;',
    '    dst = &destination + 12;\n    M2C_FIELD(&destination, s32 *, 80) = 1;\n    counter = 3;')
RELOC_PLAIN_ASM = RELOC_PACKET_ASM.replace('sb $v0, 0($v1)\n', 'sb $v0, 0($v1)\naddiu $v1, $sp, 4\naddiu $a3, $sp, 12\n')

EDITS = [
    ("sp3 = page;", "sp3 = page; use(sp0);"), ("ready = 2;", "ready = 3;"), ("sp0 = 14;", "sp0 = 300;"), ("0xF1", "241"), ("dst += 1;", "dst += 2;"), ("counter -= 1;", "counter -= 2;"), ("s8 sp0;", "u8 sp0;"),
    ("s8 *dst;", "s8 dst;"), ("(sp4)", "(sp5)"), ("extern s8 destination;", "extern volatile s8 destination;"), ("sp3 = page", "sp3 = 1"), ("s8 page", "s16 page"), ("void f", "void g"),
    ("s32 counter;", "s32 counter; s32 spare;"), ("(s32) write", "(s32) read"), ("destination", "other"), ("sp1 = 21;", "sp1 = 21; sp1 = 22;"), ("+ 12", "+ 16"), ("80", "81"), ("sp2 = 29;", "sp2 = x;"),
    ("sp5 << 8", "sp5 << 7"), ("(sp2 & 0x30) >> 2", "(sp2 & 0x300) >> 2"), ("(s32) count", "(s32) other"), ("bytes = arg + 2;", "bytes = arg + 3;"), ("src += 8;", "src += 4;"), ("u32 status;", "s32 status;"),
    ("M2C_UNK sp0;", "M2C_UNK sp0; M2C_UNK sp0;"), ("extern u8 count;", "extern u8 count; extern u8 other;"), ("return *((index * 4) + sp);", "return *((index * 8) + sp);"), ("index", "idx"), ("M2C_FIELD(&table, s32 *, 20)", "M2C_FIELD(&table, s32 *, 24)"),
    ("extern M2C_UNK table;", "extern s32 table;"), ("s32 f(s32", "s32 g(s32"), ("sp14", "sp15"), ("s32 sp0;", "s32 sp0; s32 sp0;"), ("M2C_UNK replies", "M2C_UNK replies; extern M2C_UNK replies"),
]
ASM_EDITS = [
    ("11($a2)", "10($a2)"), ("-16", "-32"), ("lwr $v2, 11", "lwr $v2, 10"), ("$a3, $sp, 12", "$a3, $sp, 16"), ("lw $v0, 0($a0)", "lw $v0, 0($a1)"), ("16($sp)", "12($sp)"), ("5($sp)", "7($sp)"), ("sll $a0", "srl $a0"),
    ("swr", "swl"), ("lwr", "lhu"), ("addiu $t0, $t0, 8", "addiu $t0, $t0, 4"), ("destination + 12", "destination + 13"), ("%lo(state + 64)", "%lo(state + 65)"), ("addiu $sp, $sp, 16", "addiu $sp, $sp, 32"),
    ("sb $a0, 3($sp)", "sb $a1, 3($sp)"), ("addiu $v0, $zero, 241", "addiu $v0, $zero, 240"), ("addiu $v0, $zero, 14", "addiu $v0, $zero, 15"), ("lbu $v0, 4($sp)\n", ""),
]
HEADERS = ["", "", "", "", "extern volatile s8 destination;", "#define bytes 1\n", "int __m2c_copy_x;", "extern int ready;"]
TABLES = [{"state": 0x80010000}, {"state": 0x80010000}, {"state": 0x80010000, "D_80010040": 0x80010040}, {"other": 0x80000000}, {}]


def sibling(rng):
    """(source, name, asm, context) from a sibling module's generator."""
    k = rng.randrange(7)
    if k == 0:
        s, n, c, lines = channel_status_drafts.case(rng)
        return s, n, "\n".join(lines), c, {}
    if k == 1:
        s, n, c, lines = message_frame_drafts.rewrite_args(rng)
        return s, n, "\n".join(lines), c, {}
    if k == 2:
        a = stack_io_drafts.request_case(rng)
        return a[0], a[1], "\n".join(a[6]), a[2], (dict(a[7]) if isinstance(a[7], (list, dict)) and a[7] else {})
    if k == 3:
        a = stack_io_drafts.inode_case(rng)
        return a[0], a[1], "\n".join(a[6]), a[2], {}
    if k == 4:
        a = packet_write_stack.FUNCTIONS["packet_write_stack.rewrite"](rng)
        return a[0], a[1], "\n".join(a[6]), a[2], {}
    if k == 5:
        a = fixed_code_stack.FUNCTIONS["fixed_code_stack.rewrite"](rng)
        return a[0], a[1], "\n".join(a[5]), "", {}
    asm = REPLY_ASM
    return REPLY, "f", asm, "", {}


def case(rng):
    k = rng.random()
    if k < .45:
        s, n, asm, ctx, table = sibling(rng)
        if rng.random() < .15:
            asm = common.mutate(rng, asm, ASM_EDITS, rounds=(1,))
        return s, n, asm, ctx, table
    options = [(PACKET, PACKET_ASM), (PAYLOAD, PACKET_ASM), (WORDS, WORDS_ASM), (REPLY, REPLY_ASM), (RELOC_REPLY, RELOC_ASM), (RELOC, RELOC_PACKET_ASM), (RELOC_PLAIN, RELOC_PLAIN_ASM)]
    src, asm = rng.choice(options)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    asm = common.mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return src, "f" if rng.random() < .97 else "nope", asm, rng.choice(HEADERS) if rng.random() < .3 else "", rng.choice(TABLES)


def rewrite_args(rng):
    s, n, asm, ctx, table = case(rng)
    flag = rng.random() < .75
    return [s, n, asm, ctx, table, flag]


def applies_args(rng):
    return [case(rng)[2]]


def py_rewrite(source, name, asm, context, table, flag):
    return module.rewrite(source, name, asm, context, table.get if flag else None)


FUNCTIONS = {"measured_stack_drafts.rewrite": rewrite_args, "measured_stack_drafts.applies": applies_args}
WRAPPERS = {"measured_stack_drafts.rewrite": py_rewrite}
