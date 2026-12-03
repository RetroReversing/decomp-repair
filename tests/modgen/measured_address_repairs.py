"""Generators for measured_address_repairs: the module's own shapes (relocation binding, swapped address add, reciprocal links,
saved global call offset, masked loop address, copy cursor, byte offsets through a generated global), mutated.
`symbols` travels as [name, address, size, kind] rows; the Python stand-in builds the real SymbolTable."""
from decomprepair import measured_address_repairs as module
from decomprepair.symbols import Symbol, SymbolTable

from . import common

BINDING = [['i', 'lui $a0, %hi(D_80117710)', 'lui $a0, %hi(D_800B6E84+0x174)'],
           ['i', 'addiu $a0, $a0, %lo(D_80117710)', 'addiu $a0, $a0, %lo(D_800B6E84+0x174)']]
BIND_SRC = '''extern char D_800B6FF8[];
void f(void) { send(D_800B6FF8); }
'''
BIND_SYMS = [["D_80117710", 0x80117710, 0, "bss"], ["D_800B6E84", 0x800B6E84, 4, "data"]]
SWAP = [['r', 'addu $a1, $v0, $v1', 'addu $a1, $v1, $v0']]
SWAP_SRC = ['''extern s32 D_800BFF04;
u16 *f(int input) { s32 i; i = input; return (u16 *)(D_800BFF04+i*8); }
''', 'Object **f(int i) { Object **p = base; return &p[(u16)i]; }', '''extern s32 D_800BFF04;
void *f(int i) { s32 k; u8 *q = x; return q + (i << 2); }
''']
LINK_SRC = 'void f(int i) { a[i].prev=&a[i-1]; a[i-1].next=&a[i]; }'
LINK_ROWS = [['i', 'sw $v1, -0x18($v1)', 'sw $v0, 4($v1)'], ['i', 'sw $v0, 4($v1)', 'sw $v1, -0x18($v1)']]
SAVED_SRC = ('extern M2C_UNK timer;\ns32 f(void) {\n    start(&timer);\n    return count(&timer - 8);\n}')
SAVED_ROWS = [[' ', op, op] for op in ('lui $s0, %hi(timer)', 'addiu $s0, $s0, %lo(timer)', 'move $a0, $s0', 'jal start', 'nop', 'jal count')] + [
    ['i', 'addiu $a0, $s0, -8', 'addiu $a0, $s0, -0x20']]
MASKED_SRC = ('void f(void *base) {\n    void *entry;\n    s32 i;\n    for (i = 0; i < 9; i++) {\n'
              '        entry = ((i & 0xFFFF) * 4) + base;\n        free(entry);\n    }\n}')
MASKED_ROWS = [[' ', op, op] for op in ('andi $v0, $s0, 0xffff', 'sll $v0, $v0, 2')] + [['r', 'addu $s1, $v0, $s2', 'addu $s1, $s2, $v0']]
CURSOR_SRC = '''void f(void *base, s32 index) {
    void *dst;
    dst = (index * 2) + base;
    M2C_FIELD(dst, u16 *, 0) = (u16) M2C_FIELD(base, u16 *, 0);
    M2C_FIELD(dst, u16 *, 2) = (u16) M2C_FIELD(base, u16 *, 2);
}'''
CURSOR_ROWS = [[' ', op, op] for op in ('lhu $v0, ($v1)', 'sll $a0, $a1, 1')] + [['r', 'addu $a0, $a0, $v1', 'addu $a0, $v1, $a0']] + [
    [' ', op, op] for op in ('sh $v0, ($a0)', 'lhu $v0, 2($v1)', 'sh $v0, 2($a0)')]

SRC_EDITS = [("D_800B6FF8", "D_800B6FF9"), ("extern char", "extern const char"), ("[]", ""), ("send(D_800B6FF8)", "send(&D_800B6FF8)"),
             ("f(void)", "f(void) { volatile int v; }"), ("i*8", "compute()*8"), ("(u16)i", "index()"), ("extern s32", "extern volatile s32"),
             ("a[i].prev", "a[i].next"), ("; a", "; /* keep */ a"), ("- 8", "- 4"), ("void *base", "u16 *base"), (") * 4)", ") * 8)"),
             ("base, u16 *, 2", "base, u16 *, 4"), ("i-1", "i-2"), ("(i * 2)", "(i * 4)"), ("&timer", "timer"), ("static", "static"),
             ("count(", "count(1, "), ("void *entry;", "u32 entry;"), ("void *dst;", "u32 dst;"), ("dst =", "dst = 0; dst =")]
ROW_EDITS = [("D_80117710", "D_80117711"), ("$a0", "$a1"), ("0x174", "0x178"), ("D_800B6E84", "D_80117710"), ("lui", "ori"), ("%hi", "%lo"),
             ("$v0", "$v1"), ("-0x20", "-0x10"), ("-8", "-4"), ("jal count", "jal other"), ("$s0", "$s1"), ("0xffff", "0xff"), ("sll", "srl"),
             ("addu $a0, $a0, $v1", "addu $a0, $a0, $v0"), ("lhu", "lbu"), ("($v1)", "($a0)"), ("2($v1)", "4($v1)"), ("sh $v0, 2", "sh $v1, 2")]
HEADERS = ["", "", "", "", "extern char D_800B6FF8[];", "extern u32 timer;", "#define arena other"]


def mutate_rows(rng, rows):
    rows = [list(r) for r in rows]
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        r = rng.choice(rows)
        k = rng.choice([1, 2])
        pairs = [(a, b) for a, b in ROW_EDITS if a in r[k]]
        if pairs:
            r[k] = common.mutate(rng, r[k], pairs, (1,))
    if rng.random() < .08:
        rows = rows[:rng.randrange(len(rows) + 1)]
    if rng.random() < .05:
        rows.append([' ', 'nop', 'nop'])
    if rng.random() < .05:
        r = rng.choice(rows) if rows else None
        if r:
            r[0] = rng.choice(['i', 'r', ' ', 'i'])
    return rows


def variants_args(rng):
    k = rng.random()
    if k < .2:
        src, rows, syms = BIND_SRC, BINDING + ([[' ', 'lui $a1, %hi(D_800B6FF8)', 'lui $a1, %hi(D_800B6FF8)']] if rng.random() < .15 else []), BIND_SYMS
        if rng.random() < .3:
            rows = rows + BINDING[:]
    elif k < .4:
        src, rows, syms = rng.choice(SWAP_SRC), SWAP, BIND_SYMS
    elif k < .55:
        src, rows, syms = LINK_SRC, LINK_ROWS, None
    elif k < .7:
        src, rows, syms = SAVED_SRC, SAVED_ROWS, None
    elif k < .85:
        src, rows, syms = MASKED_SRC, MASKED_ROWS, None
    else:
        src, rows, syms = CURSOR_SRC, CURSOR_ROWS, None
    src = common.mutate(rng, src, SRC_EDITS, (0, 0, 0, 1, 1, 2))
    rows = mutate_rows(rng, rows)
    if rng.random() < .2:
        syms = rng.choice([BIND_SYMS, BIND_SYMS, [["D_80117710", 0x80117710, 0, "func"]], [], None, [["D_80117710", 0x800B6E84 + 0x174, 0, "bss"]]])
    if syms is None and rng.random() < .8:
        syms = None
    return [src, rng.choice(["f"] * 12 + ["g"]), rng.choice(HEADERS), rows, syms]


def _variants_py(source, name, header, rows, symbols):
    table = None if symbols is None else SymbolTable([Symbol(n, a, s, k) for n, a, s, k in symbols])
    return module.variants(source, name, header, [tuple(r) for r in rows], table)


OFFSET_SRC = ['extern M2C_UNK state;\nvoid f(void) { dispatch(&state + 0x8010); }',
              'extern M2C_UNK state;\ns32 f(s32 i) { return *(&state + 0x8200 + (i * 4)); }',
              '''M2C_UNK dispatch(void *); /* extern */
extern M2C_UNK state;
s32 f(void) {
    dispatch(&state + 0x40);
    return 0;
}
''']
OFFSET_ASM = ['''lui $a0, %hi(state + 0x8010)
jal dispatch
addiu $a0, $a0, %lo(state + (0x8010 & 0xFFFF))
''', '''sll $v0, $v0, 2
lui $at, %hi(state + 0x8200)
addu $at, $at, $v0
lw $v0, %lo(state + (0x8200 & 0xFFFF))($at)
''', '''addiu $sp, $sp, -0x18
sw $ra, 0x10($sp)
lui $a1, %hi(state + 0x40)
jal dispatch
addiu $a1, $a1, %lo(state + 0x40)
lw $ra, 0x10($sp)
move $v0, $zero
jr $ra
addiu $sp, $sp, 0x18
''']
OFFSET_SRC_EDITS = [("0x8010", "0x8030"), ("0x8010);", "0x8010 * 4);"), ("state", "other"), ("(i * 4)", "(i * 8)"), ("extern M2C_UNK", "extern s32"),
                    ("dispatch(&state", "dispatch((char *)&state"), ("0x40", "0x44"), ("s32 f(void)", "s32 f(int a)"), ("return 0;", "return 1;"),
                    ("dispatch(&", "g(&"), ("0x8200", "0x8240"), ("void f", "void f2")]
OFFSET_ASM_EDITS = [("0x8010 &", "0x8030 &"), ("jal dispatch", "move $a0, $v0"), ("sll $v0, $v0, 2", "sll $v0, $v0, 3"), ("$at, $at, $v0", "$at, $at, $v1"),
                    ("0x8200 & 0xFFFF", "0x8240 & 0xFFFF"), ("%lo(state + 0x40)", "%lo(state + 0x44)"), ("$a1", "$a0"), ("move $v0, $zero", "addu $v0, $zero, $zero"),
                    ("$ra, 0x10", "$ra, 0x14"), ("-0x18", "-0x20"), ("lui $at", "lui $v1"), ("state +", "other +"), ("glabel", "glabel f\nglabel")]
OFFSET_HEADERS = ["", "", "", "extern s32 state;", "void other(s32 arg0);", "s32 dispatch(void *);", "#define arg0 1", "extern int dispatch;"]


def offset_pair(rng):
    k = rng.randrange(3)
    src = common.mutate(rng, OFFSET_SRC[k], OFFSET_SRC_EDITS, (0, 0, 0, 1, 1))
    asm = common.mutate(rng, OFFSET_ASM[k] if rng.random() < .9 else rng.choice(OFFSET_ASM), OFFSET_ASM_EDITS, (0, 0, 0, 1, 1, 2))
    return src, asm


def offsets_args(rng):
    src, asm = offset_pair(rng)
    return [src, rng.choice(["f"] * 12 + ["g"]), asm, rng.choice(OFFSET_HEADERS)]


def apply_args(rng):
    return [offset_pair(rng)[1]]


FUNCTIONS = {"measured_address_repairs.variants": variants_args, "measured_address_repairs.rewrite_byte_offsets": offsets_args,
             "measured_address_repairs.byte_offsets_apply": apply_args}
WRAPPERS = {"measured_address_repairs.variants": _variants_py}
