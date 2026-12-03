"""Generators for indexed_record_repairs: the module's own test source (records, a record table, byte decodes) mutated, with raw MIPS
words that do or do not carry the base and reload evidence."""
import importlib

from . import common

HEADER = '''typedef unsigned char u8; typedef unsigned short u16;
typedef unsigned int u32; typedef int s32; typedef float f32;'''
SOURCE = '''
typedef struct Packet { u32 ticks; u8 state; char label[3]; u8 rate; u8 mode; u8 zero; u8 pad[5]; } Packet;
typedef struct Sample { u32 clock; u32 state; } Sample;
typedef struct Input { char code[8]; Sample rows[2]; u32 total; u32 control; } Input;
typedef struct Block { Packet entries[4]; u32 totals[4]; } Block;
extern Packet D_80400000[];
extern Block *table[];
extern u8 D_80300000;
extern u32 scale;
#define MEASURE(n,t) (fraction = (f32)(t), (u32)(((f32)(u32)((n) * scale) * 2.5f) / fraction))
void update(Input *input) {
    char code[8];
    u16 first, second, index, j;
    f32 fraction;
    first = second = index = 0;
    read_code(code, input->code);
    switch (code[0]) {
    case 'Q':
        first = code[1] - '0';
        second = code[2] - '1';
        break;
    case 'P':
        second = code[6] - '1';
        index = 0;
        first = code[3] - '0';
        break;
    }
    {
        Block *block = table[first] + second;
        u16 slot = index;
        u8 count = D_80300000;
        block->totals[slot] = input->total;
        D_80300000 = count + 1;
        for (j = 0; j < 2; j++) {
            D_80400000[j].ticks = input->rows[j].clock;
            D_80400000[j].state = input->rows[j].state;
            D_80400000[j].rate = MEASURE(input->total, D_80400000[j].ticks);
            D_80400000[j].zero = 0;
            D_80400000[j].mode = input->control;
        }
        for (j = 0; j < 2; j++) {
            D_80400000[5 + j].ticks = input->rows[j].clock;
            D_80400000[5 + j].state = input->rows[j].state;
            D_80400000[5 + j].rate = MEASURE(input->total, D_80400000[5 + j].ticks);
            D_80400000[5 + j].zero = 0;
            D_80400000[5 + j].mode = input->control;
        }
    }
}
'''
CONVERT = SOURCE.replace('        for (j = 0; j < 2; j++) {\n            D_80400000[j].ticks',
                         '        for (j = 0; j < 2; j++) {\n            fraction = (f32)D_80400000[j].ticks;\n            D_80400000[j].ticks', 1).replace(
    'D_80400000[j].state = input->rows[j].state;', 'D_80400000[j].state = input->rows[j].state;', 1)
CONVERT2 = SOURCE.replace('u32 ticks;', 'volatile u32 ticks;').replace(
    '            D_80400000[j].state =', '            fraction = (f32)D_80400000[j].ticks;\n            D_80400000[j].state =')
OPERANDS = SOURCE.replace('        D_80300000 = count + 1;', '        block->totals[slot] = block->totals[slot] + 1;\n        D_80300000 = count + 1;')

EDITS = [
    ("u32 ticks;", "volatile u32 ticks;"), ("u8 state;", "volatile u8 state;"), ("u8 zero;", "volatile u8 zero;"), ("5 + j", "next() + j"), ("5 + j", "9 + j"), ("5 + j", "70 + j"), ("D_80400000[]", "D_80400000[32]"),
    ("D_80400000[]", "volatile D_80400000[]"), ("input->total,", "next(),"), ("* 2.5f", "* next()"), ("(n) * scale", "(n) * (n)"), ("u16 slot = index;", "u16 slot = first - second;"), ("block->totals[slot] =", "slot++; block->totals[slot] ="),
    ("u16 first, second, index, j;", "s32 first, second, index, j;"), (".zero = 0;\n", ".zero = 0; notify();\n"), ("mode = input->control;", "mode = D_80400000[j].zero;"), ("u8 zero;", "u8 zero2;"),
    ("u8 count = D_80300000;", "volatile u8 count = D_80300000;"), ("extern u8 D_80300000;", "extern volatile u8 D_80300000;"), ("code[2]", "code[next()]"), ("code[2]", "code[9]"), ("case 'P':", "case 'P': notify();"),
    ("char code[8];", "volatile char code[8];"), ("'0'", "'1'"), ("'1';", "0;"), ("first = code[3] - '0';", "first = 0;"), ("second = code[6] - '1';", "second = code[6] - 2;"), ("char label[3];", "char label[3]; u8 extra;"),
    ("#define MEASURE", "#define OTHER(x) x\n#define MEASURE"), ("fraction = (f32)(t)", "fraction = (f32)(t) + 1"), ("(f32)(u32)", "(f32)(s32)"), ("typedef struct Sample", "typedef union Sample"),
    ("u32 total;", "u32 total; u32 totals2[2];"), ("block->totals", "block->entries"), ("Block *block", "Block block"), ("D_80400000[j].mode", "D_80400000[j].state"), ("}\n    }\n}", "}\n    }\n    other();\n}"),
    ("D_80400000[j].ticks = input->rows[j].clock;", "D_80400000[j].ticks = input->rows[j].clock; D_80400000[j].ticks = 1;"), ("typedef struct Block { Packet entries[4];", "typedef struct Block { Packet entries[2];"),
    ("for (j = 0; j < 2; j++) {", "for (j = 0; j < 2; j++) { notify();"), ("input->rows[j].state;", "input->rows[j].state; D_80400000[j].mode = 0;"), ("u8 mode;", "u8 mode; "),
]
HEADERS = [HEADER] * 8 + ["", HEADER + "\n#define zero state\n", HEADER.replace("typedef unsigned int u32;", "typedef unsigned short u32;"), HEADER.replace("typedef unsigned int u32;", "typedef volatile unsigned int u32;"),
                          HEADER + "\n#define state st\n", HEADER.replace("typedef float f32;", "typedef double f32;")]


def assembly(rng):
    words = []
    for offset in (0, 0x50):
        words += [(0x3C018040, 'lui $at, 0x8040'), (0x00300821, 'addu $at, $at, $s0'),
                  (0xAC220000 | offset, 'sw $v0, 0($at)'), (0x3C038040, 'lui $v1, 0x8040'),
                  (0x00701821, 'addu $v1, $v1, $s0'), (0x8C630000 | offset, 'lw $v1, 0($v1)'),
                  (0x46800021, 'cvt.d.w $f0, $f0')]
    words += [(0x3C038030, 'lui $v1, 0x8030'), (0x90630000, 'lbu $v1, 0($v1)')]
    k = rng.random()
    if k < .08:
        return ""
    if k < .16:
        words = [w for w in words if w[0] != 0x46800021]
    elif k < .24:
        words = [(0xAC630000 | (w[0] & 0xFFFF) if w[0] >> 16 == 0x8C63 else w[0], w[1]) for w in words]
    elif k < .30:
        words = [(0x00000821 if w[0] == 0x00300821 else w[0], w[1]) for w in words]
    elif k < .36:
        words = words[:7]
    elif k < .40:
        words = [(w[0], w[1]) for i, w in enumerate(words) if i != 3]
    return '\n'.join(f'/* {i*4:X} {0x80001000+i*4:08X} {word:08X} */ {text}' for i, (word, text) in enumerate(words))


def make(fn):
    def args(rng):
        base = rng.choice([SOURCE] * 3 + [CONVERT, CONVERT2, CONVERT2, CONVERT2, OPERANDS])
        src = common.mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2))
        if rng.random() < .01:
            src = src.replace("}", "", 1)
        arch = rng.choice(["mips"] * 8 + ["mipsel", "x86", None])
        return [src, "update" if rng.random() < .96 else "nope", rng.choice(HEADERS), arch, assembly(rng)]
    return args


FUNCTIONS = {f"indexed_record_repairs.{fn}": make(fn) for fn in
             ("rebase", "word_captures", "store_orders", "counter_storage", "conversion_orders", "index_widths", "operand_orders", "byte_cases", "sequences", "variants")}
