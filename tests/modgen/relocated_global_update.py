"""Generators for relocated_global_update: the module's own shapes (word update, countdown, reload wrapper, branch byte,
increment, hoisted read), their machine-word listings and sources mutated. `resolve` is the generator's stand-in, `dict(table).get`."""
from decomprepair import relocated_global_update as module

from . import common

TARGET = '''
/* 00 80001000 3C028003 */ lui $v0, %hi(arena + 0x40)
/* 04 80001004 8C429120 */ lw $v0, %lo(arena + 0x40)($v0)
/* 08 80001008 3C032123 */ lui $v1, (0x21234567 >> 16)
/* 0C 8000100C 34634567 */ ori $v1, $v1, (0x21234567 & 0xFFFF)
/* 10 80001010 00430018 */ mult $v0, $v1
/* 14 80001014 00001012 */ mflo $v0
/* 18 80001018 24430017 */ addiu $v1, $v0, 23
/* 1C 8000101C 24420018 */ addiu $v0, $v0, 24
/* 20 80001020 00021243 */ sra $v0, $v0, 9
/* 24 80001024 3C018003 */ lui $at, %hi(arena + 0x40)
/* 28 80001028 AC239120 */ sw $v1, %lo(arena + 0x40)($at)
/* 2C 8000102C 03E00008 */ jr $ra
/* 30 80001030 304203FF */ andi $v0, $v0, 0x3ff
'''
DRAFT = '''
extern M2C_UNK arena;
s32 update(void) {
    s32 product;
    product = M2C_FIELD(&arena, s32 *, 0x40) * 0x21234567;
    M2C_FIELD(&arena, s32 *, 0x40) = (s32) (product + 23);
    return ((s32) (product + 24) >> 9) & 0x3ff;
}
'''
TARGET_EDITS = [("8C429120", "8C429124"), ("AC239120", "AC239124"), ("sra $v0", "srl $v0"), ("arena + 0x40", "arena"),
                ("0x21234567 >> 16", "0x21234568 >> 16"), ("addiu $v1, $v0, 23", "addiu $v1, $v0, 0x17"), ("andi $v0, $v0, 0x3ff", "andi $v0, $v0, 1023"),
                ("$v0", "$2"), ("mflo $v0", "mflo $v1"), ("\n/* 30", "\n\n/* 30"), ("lui $at", "lui $v1"), ("%lo(arena + 0x40)($at)", "%lo(arena + 0x44)($at)"),
                ("/* 00 80001000 3C028003 */ ", "glabel f\n/* 00 80001000 3C028003 */ ")]
DRAFT_EDITS = [("+ 24", "+ 25"), ("0x21234567", "0x21234568"), ("s32 update", "u32 update"), ("update(void)", "update(int a)"),
               ("0x3ff", "0x3fe"), ("arena", "other"), ("s32 product;", "s32 product;\n    s32 extra;"), ("(s32) (product + 23)", "product + 23"),
               ("M2C_FIELD(&arena, s32 *, 0x40) = (s32)", "M2C_FIELD(&arena, s32 *, 0x44) = (s32)"), ("0x40", "64"), (">> 9", ">> 10")]
SYMBOLS = [["arena", 0x800290E0], ["D_80029120", 0x80029120]]
SYMBOL_SETS = [SYMBOLS, SYMBOLS, SYMBOLS, [["arena", 0x800290E0]], [["arena", 0x800290E0], ["D_80029120", 0x80029124]], [], [["arena", 0x800290E4], ["D_80029120", 0x80029120]]]
HEADERS = ["", "", "", "", "extern volatile s32 D_80029120;", "#define arena other", "int D_80029120;", "extern u8 D_80002030;"]


def table(rng):
    return rng.choice(SYMBOL_SETS)


def flag(rng):
    return rng.choice([1, 1, 1, 1, 1, 0])


def rewrite_args(rng):
    return [common.mutate(rng, DRAFT, DRAFT_EDITS, (0, 0, 0, 1, 1, 2)), rng.choice(["update"] * 10 + ["other"]),
            common.mutate(rng, TARGET, TARGET_EDITS, (0, 0, 0, 1, 1, 2)), rng.choice(HEADERS), table(rng), flag(rng)]


def asm_only(shapes):
    def args(rng):
        asm = rng.choice(shapes)
        return [asm if rng.random() < .85 else common.mutate(rng, asm, [("lui", "lbu"), ("jr", "jr"), ("%hi(", "%lo("), (".Lskip", ".Lend")], (1,))]
    return args


def countdown_asm():
    rows = [
        ('lui $v0, %hi(arena + 64)', 0x3C028003), ('lw $v0, %lo(arena + 64)($v0)', 0x8C429120),
        ('blez $v0, .Lnonpositive', 0x18400005), ('nop', 0),
        ('addiu $v0, $v0, -1', 0x2442FFFF), ('lui $at, %hi(arena + 64)', 0x3C018003),
        ('j .Lend', 0x0800000F), ('sw $v0, %lo(arena + 64)($at)', 0xAC229120),
        ('.Lnonpositive:', None), ('bnez $v0, .Lskip', 0x14400006),
        ('addiu $v0, $zero, -1', 0x2402FFFF), ('lui $v1, %hi(arena + 72)', 0x3C038003),
        ('lw $v1, %lo(arena + 72)($v1)', 0x8C639128), ('lui $at, %hi(arena + 64)', 0x3C018003),
        ('sw $v0, %lo(arena + 64)($at)', 0xAC229120), ('sh $zero, 6($v1)', 0xA4600006),
        ('.Lskip:', None), ('.Lend:', None), ('jr $ra', 0x03E00008), ('nop', 0),
    ]
    lines = []
    address = 0
    for text, word in rows:
        if word is not None:
            text = f'/* {address:X} {address:08X} {word:08X} */ {text}'
            address += 4
        lines.append(text)
    return '\n'.join(lines)


COUNTDOWN_ASM = countdown_asm()
COUNTDOWN = '''
void tick(void) {
    if (M2C_FIELD(&arena, s32 *, 0x40) > 0) {
        M2C_FIELD(&arena, s32 *, 0x40) = (s32) (M2C_FIELD(&arena, s32 *, 0x40) - 1);
        return;
    }
    if (M2C_FIELD(&arena, s32 *, 0x40) == 0) {
        M2C_FIELD(&arena, s32 *, 0x40) = -1;
        M2C_FIELD(M2C_FIELD(&arena, void **, 0x48), s16 *, 6) = 0;
    }
    update();
}
'''
COUNTDOWN_ASM_EDITS = [("AC229120", "AC229124"), ("8C639128", "8C639129"), ("arena + 72", "arena + 64"), ("-1", "-0x1"), ("-1", "-2"),
                       ("bnez $v0, .Lskip", "bnez $v0, .Lend"), (".Lend", ".Lnonpositive"), ("sh $zero, 6", "sh $zero, 8"), ("glabel", "glabel"),
                       ("jr $ra\n", "jr $ra # x\n"), ("blez", "bgez"), ("nop", "nop /* c */"), ("addiu $v0, $zero, -1", "addiu $v0, $zero, 1"),
                       ("$v1", "$3"), ("arena + 64", "arena + 0x40"), ("arena + 72", "other + 72"), ("/* 0 00000000", "glabel f\n/* 0 00000000")]
COUNTDOWN_EDITS = [("s16 *, 6", "s16 *, 8"), ("void tick", "int tick"), ("> 0", ">= 0"), ("= -1", "= -2"), ("0x40", "0x44"), ("arena", "other"),
                   ("(s32) (M2C_FIELD(&arena, s32 *, 0x40) - 1)", "0"), ("update();", ""), ("void tick(void)", "void tick(int a)"),
                   ("0x48", "0x4C"), ("return;", "return 1;"), ("== 0", "!= 0")]


def countdown_args(rng):
    return [common.mutate(rng, COUNTDOWN, COUNTDOWN_EDITS, (0, 0, 0, 1, 1, 2)), rng.choice(["tick"] * 10 + ["f"]),
            common.mutate(rng, COUNTDOWN_ASM, COUNTDOWN_ASM_EDITS, (0, 0, 0, 1, 1, 2)), rng.choice(HEADERS), table(rng), flag(rng)]


RELOAD_LINES = [
    ('27BDFFE8', 'addiu $sp, $sp, -24'), ('AFB00010', 'sw $s0, 16($sp)'), ('00808021', 'move $s0, $a0'),
    ('3C048001', 'lui $a0, %hi(state + 256)'), ('8C840100', 'lw $a0, %lo(state + 256)($a0)'), ('AFBF0014', 'sw $ra, 20($sp)'),
    ('0C000000', 'jal set_value'), ('24050001', 'addiu $a1, $zero, 1'), ('3C058001', 'lui $a1, %hi(state + 256)'),
    ('8CA50100', 'lw $a1, %lo(state + 256)($a1)'), ('0C000000', 'jal use_value'), ('02002021', 'move $a0, $s0'),
    ('8FBF0014', 'lw $ra, 20($sp)'), ('8FB00010', 'lw $s0, 16($sp)'), ('03E00008', 'jr $ra'), ('27BD0018', 'addiu $sp, $sp, 24'),
]
RELOAD_ASM = '\n'.join(f'/* {4*i:06X} {0x80001000+4*i:08X} {word} */ {line}' for i, (word, line) in enumerate(RELOAD_LINES))
RELOAD_SOURCE = '''
extern M2C_UNK state;
void f(s32 input) {
    set_value(M2C_FIELD(&state, s32 *, 256), 1);
    use_value(input, M2C_FIELD(&state, s32 *, 256));
}
'''
RELOAD_ASM_EDITS = [("8CA50100", "8CA50104"), ("8C840100", "8C840104"), ("addiu $a1, $zero, 1", "addiu $a1, $zero, 2"), ("state + 256", "state"),
                    ("move $s0, $a0", "addu $s0, $a0, $zero"), ("move $a0, $s0", "addu $a0, $s0, $zero"), ("jal use_value", "jal set_value"),
                    ("%lo(state + 256)($a1)", "%lo((state + 256) & 0xFFFF)($a1)"), ("24", "0x18"), ("lw $ra, 20", "lw $ra, 24"),
                    ("sw $s0, 16", "sw $s0, 20"), ("jr $ra", "jr $ra"), ("state + 256", "state + 0x100"), ("$a0", "$4")]
RELOAD_EDITS = [("), 1);", "), 2);"), ("void f(s32 input)", "void f(int input)"), ("input", "arg"), ("256", "260"), ("set_value", "other"),
                ("use_value(input,", "use_value(2,"), ("state", "other"), ("void f", "s32 f"), ("(s32 input)", "(s32 a, s32 b)"), ("M2C_FIELD(&state, s32 *, 256));", "0);")]
RELOAD_SYMBOLS = [[["state", 0x80010000], ["D_80010100", 0x80010100]], [["state", 0x80010000]], [["state", 0x80010004], ["D_80010100", 0x80010100]],
                  [["state", 0x80010000], ["D_80010100", 0x80010104]], []]


def reload_args(rng):
    return [common.mutate(rng, RELOAD_SOURCE, RELOAD_EDITS, (0, 0, 0, 1, 1)), rng.choice(["f"] * 10 + ["g"]),
            common.mutate(rng, RELOAD_ASM, RELOAD_ASM_EDITS, (0, 0, 0, 1, 1, 2)), rng.choice(["", "", "", "extern u32 D_80010100;"]),
            rng.choice(RELOAD_SYMBOLS), flag(rng)]


BRANCH_BYTE_ASM = '''
/* 00 80000100 3C038000 */ lui $v1, %hi(state + 0x30)
/* 04 80000104 90632030 */ lbu $v1, %lo(state + 0x30)($v1)
/* 08 80000108 24020001 */ addiu $v0, $zero, 1
/* 0C 8000010C 14620003 */ bne $v1, $v0, .Ldone
/* 10 80000110 00000000 */ nop
/* 14 80000114 3C018000 */ lui $at, %hi(state + 0x30)
/* 18 80000118 A0202030 */ sb $zero, %lo(state + 0x30)($at)
'''
BRANCH_BYTE_SOURCE = '''
extern M2C_UNK state;
void clear_pending(void) {
    if (M2C_FIELD(&state, u8 *, 0x30) == 1) {
        M2C_FIELD(&state, u8 *, 0x30) = 0U;
        notify();
    }
}
'''
BRANCH_ASM_EDITS = [("A0202030", "A0202031"), ("90632030", "90632034"), ("addiu $v0, $zero, 1", "addiu $v0, $zero, 2"), ("state + 0x30", "state"),
                    ("bne $v1, $v0", "bne $v1, $v1"), ("lbu", "lb"), ("$v1", "$3"), ("%lo(state + 0x30)($v1)", "%lo((state + 0x30) & 0xFFFF)($v1)"),
                    ("%lo(state + 0x30)($at)", "%lo(state + 0x30 & 0xFFFF)($at)"), ("sb $zero", "sh $zero"), ("nop", "nop # c"), ("$at", "$v0"),
                    ("%hi(state + 0x30)", "%hi(state + 48)")]
BRANCH_EDITS = [("== 1", "== 2"), ("0U;", "0;"), ("0U;", "1;"), ("0x30", "0x34"), ("state", "other"), ("u8 *", "s8 *"), ("notify();", "M2C_FIELD(&state, u8 *, 0x30) = 2;"),
                ("clear_pending", "other"), ("if (", "while ("), ("== 1) {", "== 1U) {")]
BRANCH_SYMBOLS = [[["state", 0x80002000], ["D_80002030", 0x80002030]], [["state", 0x80002000]], [["state", 0x80002004], ["D_80002030", 0x80002030]], []]


def branch_args(rng):
    return [common.mutate(rng, BRANCH_BYTE_SOURCE, BRANCH_EDITS, (0, 0, 0, 1, 1)), rng.choice(["clear_pending"] * 10 + ["f"]),
            common.mutate(rng, BRANCH_BYTE_ASM, BRANCH_ASM_EDITS, (0, 0, 0, 1, 1, 2)),
            rng.choice(["", "", "", "extern volatile char state[];", "extern u8 D_80002030;"]), rng.choice(BRANCH_SYMBOLS), flag(rng)]


INCREMENT = '''
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern M2C_UNK arena;
void update(void *p) {
    use(p);
    M2C_FIELD(&arena, s32 *, 0x40) = (s32) (M2C_FIELD(&arena, s32 *, 0x40) + 1);
}
'''
INCREMENT_ASM = '''
/* 00 80001000 0C000000 */ jal use
/* 04 80001004 00000000 */ nop
/* 08 80001008 3C028003 */ lui $v0, %hi(arena + 0x40)
/* 0C 8000100C 8C429120 */ lw $v0, %lo(arena + 0x40)($v0)
/* 10 80001010 24420001 */ addiu $v0, $v0, 1
/* 14 80001014 3C018003 */ lui $at, %hi(arena + 0x40)
/* 18 80001018 AC229120 */ sw $v0, %lo(arena + 0x40)($at)
/* 1C 8000101C 03E00008 */ jr $ra
/* 20 80001020 00000000 */ nop
'''
INCREMENT_ASM_EDITS = [("8C429120", "8C429124"), ("AC229120", "AC229124"), ("addiu $v0, $v0, 1", "addiu $v0, $v0, 2"), ("arena + 0x40", "arena"),
                       ("lui $at", "lui $v1"), ("sw $v0", "sw $v1"), ("$v0", "$2"), ("jal use", "jal use\n/* 00 80001000 0C000000 */ nop"),
                       ("lw $v0", "lw $v1"), ("%lo(arena + 0x40)($at)", "%lo(arena + 0x44)($at)")]
INCREMENT_EDITS = [("+ 1);", "+ 2);"), ("(type_ptr)((s8 *)(expr) + (offset))", "(type_ptr)(side_effect())"), ("0x40", "0x44"), ("arena", "other"),
                   ("#define M2C_FIELD", "#undef M2C_FIELD\n#define M2C_FIELD"), ("use(p);", "use(p); M2C_FIELD(&arena, s32 *, 0x40) = 0;"),
                   ("update(void *p)", "update(int p)"), ("    use(p);\n", ""), ("s32 *, 0x40) = (s32)", "u8 *, 0x40) = (s32)")]
INCREMENT_SYMBOLS = SYMBOL_SETS


def increment_args(rng):
    return [common.mutate(rng, INCREMENT, INCREMENT_EDITS, (0, 0, 0, 1, 1)), rng.choice(["update"] * 10 + ["f"]),
            common.mutate(rng, INCREMENT_ASM, INCREMENT_ASM_EDITS, (0, 0, 0, 1, 1, 2)), rng.choice(HEADERS), table(rng), flag(rng)]


HOISTED_READ = '''
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern s32 arena;
void apply(s32 *p) {
    *p += M2C_FIELD(&arena, s32 *, 0x40);
}
'''
HOISTED_ASM = '''
/* 00 80001000 3C028003 */ lui $v0, %hi(arena + 0x40)
/* 04 80001004 8C429120 */ lw $v0, %lo(arena + 0x40)($v0)
/* 08 80001008 00431021 */ addu $v0, $v0, $v1
'''
HOISTED_ROWS = [
    ['>', '', 'lui $t0, %hi(bias)'], ['>', '', 'addiu $t0, $t0, %lo(bias)'], ['<', 'lui $v0, %hi(bias)', ''],
    ['i', 'lw $v0, %lo(bias)($v0)', 'lw $v0, ($t0)'],
]
ROW_EDITS = [("bias", "other"), ("$t0", "$t1"), ("lw $v0, %lo(bias)($v0)", "lw $v1, %lo(bias)($v0)"), ("($t0)", "(0)($t0)"), ("'i'", "' '")]
HOISTED_ASM_EDITS = [("8C429120", "8C429124"), ("arena + 0x40", "arena"), ("lw $v0", "lw $v1"), ("lui $v0", "lui $v1"), ("%lo(arena + 0x40)", "%lo(arena + 0x44)"),
                     ("3C028003", "3C028004")]
HOISTED_EDITS = [("0x40)", "0x44)"), ("arena", "other"), ("*p +=", "*p ="), ("s32 *, 0x40", "u8 *, 0x40"), ("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))", ""),
                 ("*p +=", "*p += M2C_FIELD(&arena, s32 *, 0x40) +")]
HOISTED_SYMBOLS = [[["arena", 0x800290E0], ["D_80029120", 0x80029120], ["bias", 0x80029120]], [["arena", 0x800290E0], ["bias", 0x80029120]],
                   [["arena", 0x800290E0], ["D_80029120", 0x80029120], ["bias", 0x80029124]], [], [["arena", 0x800290E0], ["D_80029120", 0x80029124], ["bias", 0x80029120]]]


def hoisted_args(rng):
    rows = [list(r) for r in HOISTED_ROWS]
    if rng.random() < .35:
        for _ in range(rng.choice([1, 1, 2])):
            r = rng.choice(rows)
            k = rng.randrange(3)
            r[k] = common.mutate(rng, r[k], [(a, b) for a, b in ROW_EDITS if a in r[k]] or [("x", "y")], (1,))
    if rng.random() < .1:
        rows = rows[:rng.randrange(len(rows) + 1)]
    return [common.mutate(rng, HOISTED_READ, HOISTED_EDITS, (0, 0, 0, 1, 1)), rng.choice(["apply"] * 10 + ["f"]), rows,
            common.mutate(rng, HOISTED_ASM, HOISTED_ASM_EDITS, (0, 0, 0, 1, 1)), rng.choice(HEADERS + ["#define arena other"]), rng.choice(HOISTED_SYMBOLS), flag(rng)]


def _call(func):
    def run(*args):
        *front, table, flag = args
        return getattr(module, func)(*front, resolve=dict(map(tuple, table)).get if flag else None)
    return run


def _hoisted(source, name, rows, asm, header, table, flag):
    return module.rewrite_hoisted_word_read(source, name, [tuple(r) for r in rows], asm, header, dict(map(tuple, table)).get if flag else None)


FUNCTIONS = {
    "relocated_global_update.rewrite": rewrite_args,
    "relocated_global_update.rewrite_countdown": countdown_args,
    "relocated_global_update.rewrite_reload_wrapper": reload_args,
    "relocated_global_update.rewrite_branch_byte": branch_args,
    "relocated_global_update.rewrite_increment": increment_args,
    "relocated_global_update.rewrite_hoisted_word_read": hoisted_args,
    "relocated_global_update.applies": asm_only([TARGET, TARGET.replace("8C429120", "8C429124"), COUNTDOWN_ASM]),
    "relocated_global_update.countdown_applies": asm_only([COUNTDOWN_ASM, TARGET, COUNTDOWN_ASM.replace("-1", "-0x1")]),
    "relocated_global_update.reload_applies": asm_only([RELOAD_ASM, TARGET, RELOAD_ASM.replace("move $s0, $a0", "addu $s0, $a0, $zero")]),
    "relocated_global_update.branch_byte_applies": asm_only([BRANCH_BYTE_ASM, TARGET, BRANCH_BYTE_ASM.replace("lbu", "lb")]),
}
WRAPPERS = {
    "relocated_global_update.rewrite": _call("rewrite"),
    "relocated_global_update.rewrite_countdown": _call("rewrite_countdown"),
    "relocated_global_update.rewrite_reload_wrapper": _call("rewrite_reload_wrapper"),
    "relocated_global_update.rewrite_branch_byte": _call("rewrite_branch_byte"),
    "relocated_global_update.rewrite_increment": _call("rewrite_increment"),
    "relocated_global_update.rewrite_hoisted_word_read": _hoisted,
}
