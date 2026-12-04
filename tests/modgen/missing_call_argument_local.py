"""Generators for missing_call_argument_local: the module's own shapes (a loaded field passed on, a copied register, every
site short), mutated, with callee definitions and headers that agree or disagree."""
from . import common

NAMES = ["f", "func_80001000"]

SOURCE = '''M2C_UNK release(void);                         /* extern */
extern s32 D_800B83B4;

s32 f(void *arg0) {
    s32 temp_a0;

    if (M2C_FIELD(arg0, s32 *, 0x68) == -1) {
        temp_a0 = M2C_FIELD(arg0, s32 *, 0xC4);
        if (temp_a0 != 0) {
            release();
            M2C_FIELD(arg0, s32 *, 0xC4) = 0;
        }
        D_800B83B4 += 1;
    }
    M2C_FIELD(arg0, s32 *, 0x68) = -1;
    return 1;
}
'''
ASM = '''glabel f
/* 0 80001000 00808021 */  addu       $s0, $a0, $zero
/* 4 80001004 8E030068 */  lw         $v1, 0x68($s0)
/* 10 80001010 8E0400C4 */  lw         $a0, 0xC4($s0)
/* 14 80001014 10800005 */  beqz       $a0, .L8000102C
/* 1C 8000101C 0C0094A0 */  jal        release
/* 20 80001020 00000000 */  nop
/* 24 80001024 AE0000C4 */  sw         $zero, 0xC4($s0)
'''
COPY = '''void sink(void);
s32 g(void);

void f(s32 arg0) {
    s32 var_a1;
    s32 temp_v0;

    temp_v0 = g();
    var_a1 = temp_v0 + arg0;
    sink();
}
'''
COPY_ASM = '''glabel f
/* 0 80001000 0C000400 */  jal        g
/* 4 80001004 00000000 */  nop
/* 8 80001008 00512821 */  addu       $a1, $v0, $s1
/* C 8000100C 00002021 */  addu       $a0, $zero, $zero
/* 10 80001010 0C000500 */  jal        sink
/* 14 80001014 00000000 */  nop
'''
EVERY = '''s32 show();

void f(s32 arg0) {
    s32 var_s0;
    u32 temp_a2;

    var_s0 = 0;
    if (arg0 != 0) {
        temp_a2 = var_s0 & 0xFFFF;
        show(arg0, 1);
    } else {
        show(arg0, 1);
    }
}
'''
BLOCK = '''    addiu $a1, $zero, 0x1
    andi $a2, $s0, 0xFFFF
    jal show
    addu $a0, $s1, $zero
'''
CALLEES = ['void release(void *arg0) {\n}\n', 'void release(void *arg0, s32 arg1) {\n}\n', 'void sink(s32 a, s32 b) {\n}\n',
           'void show(s32 (*cb)(s32), s8 (*box)[4], Tri *t) {\n}\n', 'void release(s32 *a) {\n  g();\n}\n']
HEADERS = ['', 'void release(void *, s32);', 'void release(void *);', 'void sink(s32, s32);', 'void show(s32, s32, ...);']

SOURCE_EDITS = [
    ("M2C_UNK release(void);", "M2C_UNK release(s32, ...);"), ("M2C_UNK release(void);", "M2C_UNK release();"),
    ("M2C_UNK release(void);", "void release(s32 a);"), ("temp_a0 != 0", "temp_a0 != 1"),
    ("            release();", "            temp_a0 += 1;\n            release();"),
    ("        D_800B83B4 += 1;", "        D_800B83B4 += 1;\n        release();"),
    ("temp_a0 = M2C_FIELD(arg0, s32 *, 0xC4);", "temp_a0 = M2C_FIELD(arg0, s32 *, 0x68);"),
    ("temp_a0 = M2C_FIELD(arg0, s32 *, 0xC4);", "temp_a0 = *(arg0 + 0xC4);"), ("release();", "release(arg0);"),
    ("s32 temp_a0;", "s32 temp_a0;\n    s32 other;"), ("s32 temp_a0;", "s32 temp_a0[2];"), ("temp_a0", "temp_a0_2"),
]
ASM_EDITS = [
    ("lw         $a0, 0xC4($s0)", "lw         $v0, 0xC4($s0)"), ("lw         $a0, 0xC4($s0)", "addiu      $a0, $zero, 0x5"),
    ("lw         $a0, 0xC4($s0)", "lw         $a0, 0x68($s0)"), ("lw         $a0, 0xC4($s0)", "lw         $a0, 0($s0)"),
    ("lw         $a0, 0xC4($s0)", "lw         $a0, %lo(D_800B83B4)($a0)"), ("lw         $a0, 0xC4($s0)", "move       $a0, $s0"),
    ("lw         $a0, 0xC4($s0)", "lh         $a0, -0x4($s0)"), ("jal        release", "jal        other"),
    ("jal        release", "jal        f"),
]


def pick(rng):
    k = rng.random()
    if k < 0.45:
        src, asm, edits_s, edits_a = SOURCE, ASM, SOURCE_EDITS, ASM_EDITS
    elif k < 0.7:
        src, asm = COPY, COPY_ASM
        edits_s = [("var_a1", "var_a1_2"), ("var_a1", "temp_s1"), ("sink();", "sink(arg0);"), ("void sink(void);", "void sink();"),
                   ("s32 var_a1;", "s32 var_a1[1];"), ("var_a1 = temp_v0 + arg0;", "var_a1 += 1;")]
        edits_a = [("$a1, $v0, $s1", "$a1, $s1, $zero"), ("addu       $a0, $zero, $zero", "lw $a0, 4($s0)"),
                   ("$a1, $v0, $s1", "move $a1, $s1"), ("jal        sink", "jal        g")]
    else:
        src = EVERY
        asm = BLOCK + BLOCK
        edits_s = [("show(arg0, 1);", "show(arg0, 1, 2);"), ("show();", "show(s32);"), ("var_s0 & 0xFFFF", "g(var_s0)"),
                   ("var_s0 = 0;", "var_s0 = 0; var_s0++;"), ("s32 show();", "s32 show(s32, s32);"), ("var_s0", "var_s0_1")]
        edits_a = [("$s0, 0xFFFF", "$s2, 0xFFFF"), ("andi $a2, $s0, 0xFFFF", "addiu $a2, $zero, 3"),
                   ("addiu $a1, $zero, 0x1", "move $a1, $zero")]
    return src, asm, edits_s, edits_a


def args(rng):
    src, asm, es, ea = pick(rng)
    src = common.mutate(rng, src, es)
    asm = common.mutate(rng, asm, ea)
    if rng.random() < 0.05:
        src += common.c_text(rng, 4)
    name = rng.choice(NAMES) if rng.random() < 0.1 else "f"
    if rng.random() < 0.05:
        asm = ""
    callees = rng.choice(CALLEES) if rng.random() < 0.3 else ""
    header = rng.choice(HEADERS) if rng.random() < 0.3 else ""
    return [src, name, asm, header, callees]


FUNCTIONS = {"missing_call_argument_local.variants": args}
