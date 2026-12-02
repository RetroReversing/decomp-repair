"""Generators for measured_relocated_lifetimes (tests/module_diff.py): the three scenarios of tests/test_measured_relocated_lifetimes.py
(narrow cosine index, callback reset, stored context slot), each with its source, rows, assembly and changed rows mutated."""
from modgen.common import mutate


def annotate(text):
    return '\n'.join(f'/* {i*4:06X} {0x80000000+i*4:08X} 00000000 */ {op}' for i, op in enumerate(text.strip().splitlines()))


COS_SRC = '''f32 __cosf(f32, s32); /* extern */
extern M2C_UNK records;
void f(s32 index) {
    s32 masked;
    void *record;
    masked = index & 0xFFFF;
    record = (masked * 100) + &records;
    M2C_FIELD(record, f32 *, 4) = __cosf(read(), masked);
}
'''
COS_ASM = '''andi $a0, $a0, 65535
sll $v0, $a0, 1
addu $v0, $v0, $a0
sll $v0, $v0, 3
addu $v0, $v0, $a0
sll $v0, $v0, 2
lui $v1, %hi(records)
addiu $v1, $v1, %lo(records)
addu $s0, $v0, $v1
jal __cosf
cvt.s.d $fa0, $fa0'''
CB_SRC = '''extern void *state;
s32 f(void) {
    prepare();
    M2C_FIELD(state, s8 *, 2) = 0;
    M2C_FIELD(state, M2C_UNK **, 8) = &onStart;
    M2C_FIELD(state, M2C_UNK **, 12) = &onStop;
    M2C_FIELD(state, s8 *, 1) = -1;
    M2C_FIELD(state, s8 *, 3) = 0;
    return 0;
}
'''
CB_ASM = '''lui $v1, %hi(state)
lw $v1, %lo(state)($v1)
sb $zero, 2($v1)
lui $a0, %hi(state)
lw $a0, %lo(state)($a0)
lui $v0, %hi(onStart)
addiu $v0, $v0, %lo(onStart)
sw $v0, 8($v1)
lui $v0, %hi(onStop)
addiu $v0, $v0, %lo(onStop)
sw $v0, 12($v1)
addiu $v0, $zero, -1
sb $v0, 1($a0)
lui $v1, %hi(state)
lw $v1, %lo(state)($v1)
move $v0, $zero
sb $zero, 3($v1)'''
CTX_SRC = '''extern void *context;
void f(void *input) {
    s32 saved;
    void *item;
    saved = begin_update();
    M2C_FIELD(context, void **, 12) = input;
    item = M2C_FIELD(context, void **, 12);
    M2C_FIELD(context, s16 *, 4) = 2;
    M2C_FIELD(context, s32 *, 16) = (s32) M2C_FIELD(item, s32 *, 8);
    end_update(saved, item);
}
'''
CTX_ASM = [
    'sw $ra, 16($sp)', 'jal begin_update', 'move $s0, $a0', 'lui $a0, %hi(context)',
    'lw $a0, %lo(context)($a0)', 'sw $s0, 12($a0)', 'lw $a1, 12($a0)', 'addiu $v1, $zero, 2',
    'sh $v1, 4($a0)', 'lw $v1, 8($a1)', 'sw $v1, 16($a0)', 'jal end_update', 'move $a0, $v0',
    'jr $ra', 'nop',
]

COS_EDITS = [("* 100", "* 200"), ("masked", "m"), ("read()", "read(masked)"), ("s32 index", "u16 index"), ("f32 __cosf(f32, s32);", "f32 __cosf(f32);"),
             ("extern M2C_UNK records;", "extern M2C_UNK other;"), ("0xFFFF", "0xFF"), ("void f", "int f"), ("    s32 masked;\n", "")]
CB_EDITS = [("s8 *, 3)", "s8 *, 5)"), ("onStop", "onOther"), ("extern void *state;", "extern int state;"), ("return 0;", "return 1;"), ("prepare();", "prepare(); __repair_reset_x();"),
            ("&onStart", "onStart"), ("s8 *, 1) = -1", "s8 *, 1) = -2")]
CTX_EDITS = [("s16 *, 4) = 2", "s16 *, 6) = 2"), ("void *item;", "void *item; void *x;"), ("s32 saved;", "s32 saved; s32 y;"), ("extern void *context;", "extern volatile void *context;"),
             ("void f(void *input)", "void f(void *input, int z)"), ("(s32) ", ""), ("void **, 12) = input", "void **, 0xC) = input"), ("end_update(saved, item)", "end_update(item, saved)"),
             ("void f", "s32 f")]


def mutate_lines(rng, lines, subs):
    lines = list(lines)
    for _ in range(rng.choice([0, 0, 1, 1, 2])):
        old, new = rng.choice(subs)
        i = rng.randrange(len(lines))
        lines[i] = lines[i].replace(old, new, 1)
    return lines


def cos_case(rng):
    src = mutate(rng, COS_SRC, COS_EDITS)
    target = mutate_lines(rng, COS_ASM.splitlines(), [("jal __cosf", "jal other"), ("65535", "0xffff"), ("%lo(records)", "%lo(rec)"), ("$fa0", "$f12"), ("sll $v0, $v0, 2", "sll $v0, $v0, 3"), ("cvt.s.d", "cvt.d.s")])
    changed = [0, 1, 2, 4, 5]
    if rng.random() < .12:
        changed = [0, 1, 2, 3, 5]
    rows = [['r', op, op.replace('$a0', '$a1')] if i in changed else [' ', op, op] for i, op in enumerate(target)]
    rows[0] = ['r', rows[0][1], rng.choice(['andi $a1, $a0, 65535', 'andi $a1, $a0, 0xffff', 'andi $a1, $a0, 255'])]
    rows[5] = ['r', rows[5][1], rng.choice(['sll $v0, $v0, 4', 'sll $v0, $v0, 4', 'sll $v0, $v0, 3'])]
    return [src, "f" if rng.random() < .96 else "g", rng.choice(["", "", "int f(int);"]), rows, annotate("\n".join(target)) if rng.random() < .95 else rng.choice(["", None]), changed]


def cb_case(rng):
    src = mutate(rng, CB_SRC, CB_EDITS)
    target = mutate_lines(rng, CB_ASM.splitlines(), [("%lo(onStop)", "%lo(onOther)"), ("move $v0, $zero", "addu $v0, $zero, $zero"), ("sb $zero, 3($v1)", "sb $zero, 5($v1)"), ("sb $zero, 2($v1)", "sb $zero, 0x2($v1)")])
    rows = []
    for i, op in enumerate(target):
        cand = op.replace('$v1', '$v0') if i < 3 else op.replace('$a0', '$v1') if i in (3, 4, 12) else op
        rows.append(['r' if op != cand else ' ', op, cand])
    changed = [0, 1, 2, 3, 4, 12]
    if rng.random() < .1:
        changed = [0, 1, 2, 3, 4, 11]
    return [src, "f" if rng.random() < .96 else "g", rng.choice(["", "", "int h;"]), rows, annotate("\n".join(target)), changed]


def ctx_case(rng):
    src = mutate(rng, CTX_SRC, CTX_EDITS)
    target = mutate_lines(rng, CTX_ASM, [("lw $a1, 12($a0)", "lw $a1, 16($a0)"), ("12($a0)", "0xC($a0)"), ("addiu $v1, $zero, 2", "addiu $v1, $zero, 3"), ("sh $v1, 4($a0)", "sh $v1, 0x4($a0)"), ("jal end_update", "jal stop"), ("$s0", "$s1")])
    rows = [['r', op, 'move $a1, $s0'] if op.startswith('lw $a1, ') else [' ', op, op] for op in target]
    changed = [i for i, r in enumerate(rows) if r[0] == 'r'] or [6]
    if rng.random() < .1:
        rows = rows[:rng.randint(10, 32)]
    return [src, "f" if rng.random() < .96 else "g", rng.choice(["", "", "int h;", "extern void *context;"]), rows, "\n".join(target), changed]


def args(rng):
    return rng.choice([cos_case, cb_case, ctx_case])(rng)


FUNCTIONS = {"measured_relocated_lifetimes.variants": args}
