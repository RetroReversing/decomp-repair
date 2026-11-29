"""Generators for indexed_symbol_records (tests/module_diff.py): m2c drafts of address-named record tables and the asm giving widths.

One op per address in the asm: Python picks among several different widths by set iteration order (hash seed), which no
differential test can reproduce."""
from . import common

NAMES = ["f", "func_8000C000", "init"]

DRAFT = '''/* é */
typedef int M2C_UNK;
extern M2C_UNK D_80100000;
extern M2C_UNK D_80100002;
extern M2C_UNK D_80100008;

void f(void) {
    s32 temp_s0;
    s32 temp_v0;
    u16 i;
    u16 j;

    for (i = 0; i < 7; i++) {
        temp_s0 = i * 0x20;
        g(temp_s0 + &D_80100000);
        *(&D_80100000 + temp_s0) = i;
        *(&D_80100002 + temp_s0) = 0;
        for (j = 0; j < 3; j++) {
            temp_v0 = (j * 8) + (i * 0x20);
            *(&D_80100008 + temp_v0) = 0;
            *(&D_80100008 + 4 + temp_v0) = 0;
        }
    }
}
'''
ASM = '''
    sh         $s1, %lo(D_80100000)($at)
    sh         $zero, %lo(D_80100002)($at)
    sw         $zero, %lo(D_80100008)($at)
    sw         $zero, %lo(D_80100008 + 0x4)($at)
'''
CARRIED = '''extern u16 D_80200000[];
extern s8 D_80100000;
extern s8 D_80100002;
extern s8 D_80100006;
extern s8 D_80100028;

void f(void) {
    s32 temp_v0;
    s32 i;
    s32 j;
    s32 off;

    j = 0;
    do {
        temp_v0 = j * 0x70;
        *(&D_80100000 + temp_v0) = 0;
        *(&D_80100002 + temp_v0) = 0;
        i = 0;
        off = 0 * 2;
loop_2:
        *(off + ((j * 0x70) + &D_80100006)) = *(off + D_80200000);
        i += 1;
        off = i * 2;
        if (i < 0x10) {
            goto loop_2;
        }
        *(&D_80100028 + temp_v0) = 0;
        j += 1;
    } while (j < 4);
}
'''
CARRIED_ASM = '''
    sh         $zero, %lo(D_80100000)($at)
    sb         $zero, %lo(D_80100002)($at)
    sw         $zero, %lo(D_80100028)($at)
'''
CASTED = '''extern char D_80100000[];
void f(s32 i) {
    *(s16 *)(D_80100000 + (i * 0x10)) = 1;
    *(s32 *)((u8 *)&D_80100000 + 4 + (i * 0x10)) = 2;
    *((u8 *) (((u8 *) (&D_80100000)) + (i * 0x10) + 8)) = 3;
}
'''
BYTEBASE = '''typedef int M2C_UNK;
extern M2C_UNK D_80100001;
extern M2C_UNK D_80100010;
extern M2C_UNK D_80100018;

void f(void) {
    s32 off;
    u16 i;

    off = i * 0x64;
    if (*(&D_80100001 + off) == 2) {
        *(&D_80100018 + off) = 0;
    }
    i = *(&D_80100010 + off);
}
'''
BYTEBASE_ASM = '''
    lbu        $v0, %lo(D_80100001)($at)
    lhu        $a1, %lo(D_80100010)($at)
    swc1       $f0, %lo(D_80100018)($at)
'''

BASES = [(DRAFT, ASM), (CARRIED, CARRIED_ASM), (CASTED, ""), (BYTEBASE, BYTEBASE_ASM), (DRAFT, ""), (CASTED, ASM)]
EDITS = [
    ("temp_s0 = i * 0x20;", "temp_s0 = i * 0x6;"), ("temp_s0 = i * 0x20;", "temp_s0 = i * 0x28;"), ("temp_s0 = i * 0x20;", "temp_s0 = i * 010;"),
    ("g(temp_s0 + &D_80100000);", "g(&D_80100002);"), ("g(temp_s0 + &D_80100000);", "g(&D_80100000 + temp_s0);"), ("g(temp_s0 + &D_80100000);", ""),
    ("(j * 8)", "(j * 4)"), ("(j * 8)", "(j * 0x8U)"), ("j < 3", "j < 2"), ("extern M2C_UNK D_80100008;", "extern s32 D_80100008;"),
    ("extern M2C_UNK D_80100002;\n", ""), ("*(&D_80100002 + temp_s0) = 0;", "*(&D_80100002 + temp_s0) = 0; *(&D_8010000A + temp_s0) = 1;"),
    ("&D_80100008 + 4", "&D_80100008 + 6"), ("&D_80100008 + 4", "&D_80100008 + 0x10"), ("typedef int M2C_UNK;", "typedef int M2C_UNK;\ntypedef int IndexedRow;"),
    ("*(&D_80100002 + temp_s0) = 0;", "*(&D_80100003 + temp_s0) = 0;"), ("*(&D_80100000 + temp_s0) = i;", "*(&D_80100000 + temp_s0) = i; temp_s0 = 4;"),
    ("off = 0 * 2;", "off = 0 * 4;"), ("off = i * 2;", "off = i * 4;"), ("i = 0;\n        off", "i = 1;\n        off"), ("off = i * 2;", "off = i * 2; use(off);"),
    ("*(off + D_80200000)", "*(off + D_80100010)"), ("extern u16 D_80200000[];", "extern u32 D_80200000[];"), ("goto loop_2;", "goto loop_2; use(&off);"),
    ("*(s16 *)", "*(u16 *)"), ("*(s32 *)", "*(s16 *)"), ("(i * 0x10)", "(i * 0x10U)"), ("+ 6", "+ 5"), ("+ 8", "+ 0xC"), ("+ 4", "+ 6"),
    ("lbu ", "lb  "), ("lhu ", "lh  "), ("swc1", "sw  "), ("sw         $zero, %lo(D_80100008)", "sh         $zero, %lo(D_80100008)"),
    ("%lo(D_80100008 + 0x4)", "%lo(D_80100008 + 010)"), ("%lo(D_80100008 + 0x4)", "%lo(D_80100008 + 4)"), ("sh         $s1", "lhu        $s1"),
    ("*(&D_80100001 + off) == 2", "*(&D_80100001 + off) == 2 && g(&D_80100001)"), ("off = i * 0x64;", "off = i * 0x66;"), ("off = i * 0x64;", "off = i * 0x60;"),
]


def args(rng):
    name = rng.choice(NAMES)
    if rng.random() < 0.03:
        return [common.c_text(rng, 20), name, "", ""]
    src, asm = rng.choice(BASES)
    both = src + "\0" + asm
    both = common.mutate(rng, both, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    src, asm = both.split("\0")
    header = "" if rng.random() < 0.9 else rng.choice(["extern s16 D_80100002;", "extern char D_80100000[];", "typedef int x;"])
    fn = name if rng.random() < 0.95 else "other"
    return [src.replace("void f(", f"void {fn}("), name, header, asm]


FUNCTIONS = {"indexed_symbol_records.variants": args}
