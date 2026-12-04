"""Generators for kmc_cast_repairs (tests/module_diff.py): the module's own scenarios (typed loads, truncated literals, unsigned byte arrays and
stores, halfword loads, a float table lookup) as source plus measured rows, with edits that break each guard."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate

LOADS = [('|', 'lwc1 $f0, ($v1)', 'lbu $v0, ($v1)'), ('>', '', 'mtc1 $v0, $f0'), ('>', '', 'cvt.s.w $f0, $f0'), ('|', 'lw $v0, ($v1)', 'lbu $v0, ($v1)')]
RMW = [('r', 'lui $s2, 0x2000', 'lui $v0, 0x2000'), (' ', 'jal action', 'jal action'), (' ', 'lw $v0, 0x88($s1)', 'lw $v0, 0x88($s1)'), ('<', 'or $v0, $v0, $s2', ''),
       (' ', 'sw $v0, 0x88($s1)', 'sw $v0, 0x88($s1)')]
ROWS_ARRAY = [('|', 'lbu $v0, %lo(table)($at)', 'lb $v0, %lo(table)($at)')]
ROWS_INDIRECT = [(' ', 'lui $a2, %hi(table)', 'lui $a2, %hi(table)'), (' ', 'addiu $a2, $a2, %lo(table)', 'addiu $a2, $a2, %lo(table)'), ('|', 'lbu $v0, ($a2)', 'lb $v0, ($a2)')]
ROWS_HALF = [('|', 'lhu $v0, %lo(table)($at)', 'lb $v0, %lo(table)($at)')]
ROWS_STORE = [ROWS_ARRAY[0], ('i', 'addiu $v0, $zero, 0xff', 'addiu $v0, $zero, -1'), (' ', 'lui $at, %hi(marker)', 'lui $at, %hi(marker)'), (' ', 'jr $ra', 'jr $ra'),
              (' ', 'sb $v0, %lo(marker)($at)', 'sb $v0, %lo(marker)($at)')]
CONSTANT = ('i', 'addiu $v0, $zero, 0xff', 'addiu $v0, $zero, -1')
ROWS_BYTES = [CONSTANT, (' ', 'sb $v0, 0x28($s1)', 'sb $v0, 0x28($s1)'), (' ', 'j update+0x40', 'j update+0x40'), (' ', 'sb $v0, 0x29($s1)', 'sb $v0, 0x29($s1)'),
              CONSTANT, (' ', 'lui $at, %hi(flag)', 'lui $at, %hi(flag)'), (' ', 'sb $v0, %lo(flag)($at)', 'sb $v0, %lo(flag)($at)')]
ROWS_SHARED = [('i', 'addiu $s4, $zero, 0xff', 'addiu $s5, $zero, -1'), ('r', 'sb $s4, 4($s2)', 'sb $s5, 4($s2)'), ('r', 'div $zero, $s4, $v0', 'div $zero, $v0, $v1'),
               ('r', 'sb $s4, 5($s2)', 'sb $s5, 5($s2)')]

S_TYPED = '''
extern f32 loaded_float;
extern s32 loaded_word;
void update(u8 *base, int select) {
    u8 *p;
    p = base;
    if (select) {
        loaded_float = (f32)*p;
    } else {
        loaded_word = (s32)*p;
    }
}
'''
S_LITERAL = 'void update(s32 *p) { *p = (s32)(*p | (unsigned short)0x20000000); }'
S_ARRAY = '''
extern char label[];
extern char table[];
s32 read(u32 index) {
    publish(label);
    return *(table + index);
}
'''
S_STORE = '''extern char table[];
extern s8 marker;
s32 read(s32 index) {
    marker = 255;
    return *(table + index);
}
'''
S_BYTES = '''extern s8 flag;
void update(void *record) {
    M2C_FIELD(record, s8 *, 0x28) = 255;
    M2C_FIELD(record, s8 *, 0x29) = 255;
    M2C_FIELD(record, s8 *, 0x2A) = 255;
    flag = 0xFF;
}
'''
S_SHARED = """void f(void *p, s16 divisor) {
    (*(s8 *)((char *)(p) + 4)) = 0xFF;
    M2C_FIELD(p, s8 *, 5) = 255;
    M2C_FIELD(p, s8 *, 7) = 255;
    use(255 / divisor);
}
"""
S_FLOAT = '''
extern M2C_UNK samples;
f32 sample(s32 i) {
    return *(&samples + ((i & 0xFF) * 4));
}
'''
ASM_FLOAT = '''
andi $a0, $a0, 0xff
sll $a0, $a0, 2
lui $at, %hi(samples)
addu $at, $at, $a0
jr $ra
lwc1 $f0, %lo(samples)($at)
'''

E_TYPED = [("(f32)*p", "*(f32 *)p"), ("u8 *p;", "volatile u8 *p;"), ("u8 *p;", "s32 *p;"), ("(s32)*p", "(float)*p"), ("(s32)*p", "(u32)*p"), ("extern s32 loaded_word;", ""),
           ("extern f32 loaded_float;", "extern int loaded_float;"), ("loaded_float = ", "loaded_float = /* c */ "), ("*p;\n    } else", "*p;\n    p = 0;\n    } else"),
           ("(s32)*p", "(s32)*q")]
E_LITERAL = [("0x20000000", "0x10000000"), ("|", "||"), ("(unsigned short)", "(u16)"), ("(unsigned short)", "(unsigned  char)"), ("0x20000000", "536870912"), ("unsigned short", "u8"),
             ("*p | ", "*p | (unsigned short)0x20000000 | "), ("0x20000000", "0x0"), ("0x20000000", "0x2000000000")]
E_ARRAY = [("extern char table[];", "extern char table[]; extern char table[];"), ("publish(label)", "publish(table)"), ("return *(table + index);", "*(table + index) = 0;"),
           ("*(table + index)", "*(u16 *)(table + index)"), ("extern char table[];", "extern unsigned char table[];"), ("table + index", "label + index"), ("s32 read(u32", "s32 read(s32"),
           ("return", "return 0 +"), ("publish(label);", "publish(*(label + index));"), ("*(table + index)", "(*(table + index))++")]
E_STORE = [("marker = 255", "marker = 127"), ("marker = 255", "marker = 0xFF"), ("extern s8 marker;", ""), ("extern char", "extern unsigned char"), ("marker = 255;", "marker = 255; marker = 255;")]
E_BYTES = [("0x2A", "0x29"), ("flag = 0xFF;", "flag = 0x7F;"), ("    flag =", "    volatile int status;\n    flag ="), ("s8 *, 0x28", "s16 *, 0x28"), ("extern s8 flag;", ""),
           ("M2C_FIELD(record, s8 *, 0x28) = 255;", "(*(s8 *)((char *)(record) + 0x28)) = 255;"), ("0x28", "010"), ("= 255;", "= 255 ;")]
E_SHARED = [("5) = 255", "6) = 255"), ("use(255 / divisor)", "use(255)"), ("0xFF", "0x7F"), ("s8 *", "u8 *")]


def tweak_rows(rng, rows):
    rows = [list(r) for r in rows]
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        if not rows:
            break
        i = rng.randrange(len(rows))
        k = rng.random()
        if k < .2:
            rows.pop(i)
        elif k < .4:
            rows[i][0] = rng.choice([' ', 'r', '|', 'i'])
        elif k < .7:
            rows[i][rng.choice([1, 2])] = rng.choice(["nop", "lbu $v0, 4($v1)", "lb $v0, %lo(label)($at)", "addiu $v0, $zero, 255", "move $s2, $v0", "jr $ra", "sb $v1, 0x28($s1)",
                                                       "lui $v1, 1", "addiu $v0, $zero, -0x1", "sw $v0, 0x28($s1)", "lhu $v0, %lo(table)($at)", "lui $at, %hi(label)"])
        elif k < .85:
            rows[i][1], rows[i][2] = rows[i][2], rows[i][1]
        else:
            rows.insert(i, [' ', 'nop', 'nop'])
    return rows


SCENARIOS = [(S_TYPED, E_TYPED, LOADS, "update"), (S_LITERAL, E_LITERAL, RMW, "update"), (S_ARRAY, E_ARRAY, ROWS_ARRAY, "read"), (S_ARRAY, E_ARRAY, ROWS_INDIRECT, "read"),
             (S_ARRAY, E_ARRAY, ROWS_HALF, "read"), (S_STORE, E_STORE, ROWS_STORE, "read"), (S_BYTES, E_BYTES, ROWS_BYTES, "update"), (S_SHARED, E_SHARED, ROWS_SHARED, "f")]


def variants_args(rng):
    src, edits, rows, name = rng.choice(SCENARIOS)
    if rng.random() < .1:
        _, _, rows, _ = rng.choice(SCENARIOS)
    src = mutate(rng, src, edits, rounds=(0, 0, 0, 1, 1, 2))
    rows = tweak_rows(rng, rows)
    header = rng.choice([""] * 6 + ["extern char table[];", "extern s8 marker;", "extern s8 flag;", "extern char label[];"])
    flags = rng.choice([[], [], [], ["-fstrict-aliasing"], ["-O2"]])
    return [src, name if rng.random() < .95 else "g", header, rows, flags]


def float_args(rng):
    src = mutate(rng, S_FLOAT, [("M2C_UNK", "s32"), ("(i & 0xFF)", "i"), ("(i & 0xFF)", "(i & 255)"), ("f32 sample", "s32 sample"), ("s32 i", "s32 i, s32 j"), ("* 4", "* 8"),
                                 ("extern M2C_UNK samples;", "extern M2C_UNK samples; extern M2C_UNK samples;"), ("return", "return 0 +")], rounds=(0, 0, 1, 1))
    asm = mutate(rng, ASM_FLOAT, [("sll $a0, $a0, 2", "sll $a0, $a0, 3"), ("lwc1 $f0", "lw $v0"), ("lwc1 $f0", "lwc1 $fv0"), ("sll $a0, $a0, 2", "sll $a0, $a0, 0x2"), ("jr $ra", "nop"),
                              ("%lo(samples)", "%lo(other)"), ("addu $at, $at, $a0", "addu $at, $at, $a1"), ("$4", "$4")], rounds=(0, 0, 1, 1))
    return [src, "sample" if rng.random() < .95 else "f", asm, rng.choice(["", "", "", "extern s32 samples;"])]


def float_applies(rng):
    return [float_args(rng)[2]]


FUNCTIONS = {"kmc_cast_repairs.variants": variants_args, "kmc_cast_repairs.rewrite_float_table": float_args, "kmc_cast_repairs.float_table_applies": float_applies}
