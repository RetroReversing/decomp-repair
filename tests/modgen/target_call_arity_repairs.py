"""Generators for target_call_arity_repairs: `calls` on assembly built from the module's own shapes (constants, delay slots, stores,
branches, float arguments), `variants` and `measured_variants` on the module's test sources with their assembly, all mutated."""
import random

from decomprepair import target_call_arity_repairs as module

from . import common

SOURCE = """void osCreateMesgQueue();
void g(s32, s32, s32);

void f(void) {
    osCreateMesgQueue(D_A, D_B, 8);
    osCreateMesgQueue(D_C, D_D);
    g(1, 2, 3);
}
"""
ASM = """/* 0 */  lui        $a0, %hi(D_A)
/* 4 */  addiu      $a2, $zero, 0x8
/* 8 */  jal        func_800A1BB0
/* c */  nop
/* 10 */  addiu      $a2, $zero, 0x1
/* 14 */  jal        func_800A1BB0
/* 18 */  lui        $a0, %hi(D_C)
/* 1c */  addiu      $a0, $zero, 0x1
/* 20 */  jal        g
/* 24 */  addiu      $a1, $zero, 0x2
"""
CONSUMED = """void put(void);
void pick(s32);
extern u8 D_X;
extern u8 D_Y;

void f(void) {
    D_Y = D_X;
    put(D_X);
    pick(D_X);
}
"""
CONSUMED_ASM = """/* 0 */  lui        $a0, %hi(D_X)
/* 4 */  lbu        $a0, %lo(D_X)($a0)
/* 8 */  lui        $at, %hi(D_Y)
/* c */  sb         $a0, %lo(D_Y)($at)
/* 10 */  jal        put
/* 14 */  nop
/* 18 */  lui        $a0, %hi(D_X)
/* 1c */  lbu        $a0, %lo(D_X)($a0)
/* 20 */  addiu      $v0, $zero, 0x3
/* 24 */  beq        $a0, $v0, .L1
/* 28 */  nop
/* 2c */  jal        pick
/* 30 */  nop
.L1:
"""
THROUGH = """void put();
void f(void *p) {
    void *r = *(void **)p;
    *(int *)((char *)r + 0x28) = 1;
    put(3, r);
}
"""
THROUGH_ASM = """/* 0 */  lw         $a1, 0x0($s1)
/* 4 */  lw         $v1, 0x28($a1)
/* 8 */  addiu      $a0, $zero, 0x3
/* c */  jal        put
/* 10 */  sw         $v1, 0x28($a1)
"""
MERGED = """void put();
void other();
void f(void *p, int a) {
    void *r = *(void **)p;
    *(int *)((char *)r + 0x28) = 1;
    put(3, r);
    other(3, r);
    wrap(get(a, r), r);
}
"""
MERGED_ASM = """/* 0 */  lw         $a1, 0x0($s1)
/* 4 */  lw         $v1, 0x28($a1)
/* 8 */  addiu      $a0, $zero, 0x3
/* c */  jal        put
/* 10 */  sw         $v1, 0x28($a1)
/* 14 */  lw         $a1, 0x4($s1)
/* 18 */  lw         $v0, 0x28($a1)
/* 1c */  jal        other
/* 20 */  addiu      $a0, $zero, 0x3
/* 24 */  lw         $a1, 0x0($s1)
/* 28 */  sw         $v0, 0x10($a1)
/* 2c */  jal        renamedget
/* 30 */  lbu        $a0, 0x8($s2)
/* 34 */  jal        renamedwrap
/* 38 */  andi       $a0, $v0, 0xFFFF
"""
GLOBAL = """extern void *state;
int g();
void f(int value) {
    int saved = g(1);
    g(saved, state);
}
"""
GLOBAL_ASM = """addiu $a0, $zero, 1
jal g
nop
move $a0, $s0
jal g
nop
"""
LEAD = """s32 check(void *owner, u16, u16, u16);
s32 run(void *owner, u16 x, u16 y, u16 z) {
    return check(owner, x, y, z);
}
"""
LEAD_ASM = """jal prepare
nop
move $a0, $s0
move $a1, $s1
jal check
move $a2, $s2
"""
FLOAT = """f32 wave(f32);
void f(f32 x) { wave(x); wave(x); }
"""
FLOAT_ASM = """jal wave
mov.s $fa0, $fs0
jal wave
mov.s $f12, $f20
"""
COPY = """void two(s32, s32);
void f(void) { two(0x40, 0x40, 0x40); }
"""
COPY_ASM = """addiu $a1, $zero, 0x40
addu $a2, $a1, $zero
jal two
addiu $a0, $zero, 1
"""
CASES = [(SOURCE, "f", ASM), (CONSUMED, "f", CONSUMED_ASM), (THROUGH, "f", THROUGH_ASM), (MERGED, "f", MERGED_ASM), (GLOBAL, "f", GLOBAL_ASM), (LEAD, "run", LEAD_ASM),
         (FLOAT, "f", FLOAT_ASM), (COPY, "f", COPY_ASM)]
SRC_EDITS = [
    ("D_C, D_D", "D_C, D_D, 9"), ("g(1, 2, 3)", "g(1, 2)"), ("g(1, 2, 3)", "g(1, 2, 3, 4)"), ("void g(s32, s32, s32);", "void g(s32, s32);"), ("void g(s32, s32, s32);", "void g();"), ("put(D_X)", "put()"),
    ("pick(D_X)", "pick(D_X, 1)"), ("put(3, r)", "put(3)"), ("get(a, r)", "get(a)"), ("g(saved, state)", "g(saved, get())"), ("extern void *state;", "extern volatile void *state;"), ("check(owner,", "check(next(),"),
    ("void f", "#define state get()\nvoid f"), ("f32 wave(f32);", "f32 wave(float);"), ("wave(x); wave(x)", "wave(x)"), ("two(0x40, 0x40, 0x40)", "two(0x40, 0x40)"), ("void two(s32, s32);", "void two(s32, s32, s32);"),
    ("s32 check(void *owner, ", "s32 check(void *p, "), ("u16 x, u16 y, u16 z", "u16 x, u16 y, u32 z"), ("void *owner,", "void *owner, void *other,"), ("{", "{ int q;"),
]
ASM_EDITS = [
    ("$a2, $zero, 0x8", "$a2, $zero, 8"), ("jal        func_800A1BB0", "jal        func_800A1BB1"), ("0x1\n", "0x7\n"), ("lbu        $a0", "lw         $a0"), ("sb         $a0", "sw         $a0"), ("beq        $a0", "bne        $a0"),
    ("addiu      $a0, $zero, 0x3", "addiu      $a0, $zero, 3\nsll $a1, $a0, 2"), ("sw         $v1, 0x28($a1)", "sw         $v1, 0x28($a2)"), ("move $a1, $s1", "move $a1, $a0"), ("move $a0, $s0\n", "move $a0, $a0\n"),
    ("mov.s $fa0, $fs0", "mtc1 $v0, $f12"), ("addu $a2, $a1, $zero", "or $a2, $a1, $zero"), ("jal two", "jal func_80001000"), ("nop", "addiu $a3, $zero, 4"), ("jal        g", "jal        h"),
    ("lui        $a0, %hi(D_A)", "lui        $a0, %hi(D_A)\naddiu $a0, $a0, %lo(D_A)"), ("addiu $a1, $zero, 0x40", "ori $a1, $zero, 0x40"), ("move $a2, $s2", "move $a2, $s2\nmove $a3, $s3"),
]
REGS = ["$a0", "$a1", "$a2", "$a3", "$v0", "$v1", "$s0", "$t0", "$f12", "$f14", "$fa0"]
OPS = ["addiu {r}, $zero, {n}", "ori {r}, $zero, {n}", "move {r}, $zero", "move {r}, {q}", "addu {r}, {q}, $zero", "or {r}, {q}, {q}", "lw {r}, {n}({q})", "lbu {r}, %lo(D_A)({q})", "lui {r}, %hi(D_B)",
       "addiu {r}, {r}, %lo(D_B)", "sw {r}, {n}($sp)", "sb {q}, {n}({r})", "beq {r}, {q}, .L1", "bnez {r}, .L1", "sll {r}, {q}, 2", "mfhi {r}", "mult {r}, {q}", "mtc1 {q}, $f12", "mov.s $f12, $f20", "subu {r}, {q}, {r}",
       "daddiu {r}, $zero, {n}", "lh {r}, 0({q})", "nop", "sw {r}, 0x28({q})", "lw {r}, 0x28({q})", "addiu {r}, $zero, -{n}"]


def random_asm(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        for _ in range(rng.randint(0, 4)):
            lines.append(rng.choice(OPS).format(r=rng.choice(REGS), q=rng.choice(REGS), n=rng.choice(["1", "0x8", "0x40", "3", "0x10", "12", "010", "0"])))
        lines.append(f"jal {rng.choice(['put', 'pick', 'g', 'func_800A1BB0', 'wave'])}" + rng.choice(["", " + 0x4"]))
        if rng.random() < .85:
            lines.append(rng.choice(OPS).format(r=rng.choice(REGS), q=rng.choice(REGS), n=rng.choice(["1", "0x8", "0x40", "2"])))
        else:
            lines.append("nop")
    return "\n".join(("/* %x */  " % (i * 4) if rng.random() < .5 else "") + line for i, line in enumerate(lines))


def case(rng):
    src, name, asm = rng.choice(CASES)
    src = common.mutate(rng, src, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    asm = common.mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .03:
        asm = ""
    if rng.random() < .01:
        src = src.replace("}", "", 1)
    return src, name if rng.random() < .97 else "nope", asm


def variants_args(rng):
    return list(case(rng))


def calls_args(rng):
    asm = random_asm(rng) if rng.random() < .5 else case(rng)[2]
    return [asm, rng.random() < .5, rng.random() < .5]


MEASURED = [
    ("s32 convert(s32, s32);\nvoid f(s32 *p) { *p = convert(*p, 0x1000040); }\n", "f",
     ['lui $a1, 0x100', 'ori $a1, $a1, 0x40', 'or $v0, $v0, $a1', 'jal convert', 'addu $a0, $a0, $v0'],
     ['lui $a1, 0x100', 'ori $a1, $a1, 0x40', 'or $v0, $v0, $a2', 'jal convert', 'addu $a0, $a0, $v0'], False),
    ("s32 lock();\nextern void *global_pointer;\nvoid f(void) {\n    s32 token = lock(1);\n    lock(token, global_pointer);\n}\n", "f",
     ['jal lock', 'addiu $a0, $zero, 1', 'lui $a1, %hi(global_pointer)', 'lw $a1, %lo(global_pointer)($a1)', 'lw $v0, ($a1)', 'move $a0, $v0', 'jal lock', 'nop'],
     ['jal lock', 'addiu $a0, $zero, 1', 'lui $a1, %hi(global_pointer)', 'lw $a1, %lo(global_pointer)($a1)', 'lw $v0, ($a1)', 'move $a0, $v0', 'lui $a1, %hi(global_pointer)', 'jal lock', 'lw $a1, %lo(global_pointer)($a1)'], True),
]
M_EDITS = [("0x1000040", "side_effect()"), ("void *global_pointer", "void *volatile global_pointer"), ("void f(void)", "void f(void *global_pointer)"), ("lock(1)", "lock(1, 2)"), ("convert(*p, 0x1000040)", "convert(*p)"),
           ("convert(s32, s32)", "convert(s32)"), ("lock(token, global_pointer)", "lock(token, global_pointer, 3)"), ("lock(token, global_pointer)", "lock(token, 7)"), ("s32 lock()", "s32 lock(s32)")]


def measured_args(rng):
    src, name, target, candidate, split = rng.choice(MEASURED)
    src = common.mutate(rng, src, M_EDITS, rounds=(0, 0, 1, 1, 2))
    target, candidate = list(target), list(candidate)
    if rng.random() < .3:
        candidate = [c.replace("convert", "other") if rng.random() < .2 else c for c in candidate]
    if rng.random() < .15:
        candidate = list(target)
    if split:
        rows = [("o", a, "") for a in target] + [("o", "", b) for b in candidate]
    else:
        n = min(len(target), len(candidate))
        rows = [("o" if rng.random() < .9 else " ", a, b) for a, b in zip(target[:n], candidate[:n])]
    if rng.random() < .05 and rows:
        rows.pop(rng.randrange(len(rows)))
    header = rng.choice(["", "", "", "#define global_pointer get()", "extern void *global_pointer;"])
    return [src, name, "\n".join(target), rows, header]


FUNCTIONS = {"target_call_arity_repairs.calls": calls_args, "target_call_arity_repairs.variants": variants_args,
             "target_call_arity_repairs.measured_variants": measured_args}


def _py_calls(asm, consumed, through):
    return [(callee, regs) for callee, regs in module.calls(asm, consumed, through)]


WRAPPERS = {"target_call_arity_repairs.calls": _py_calls}
