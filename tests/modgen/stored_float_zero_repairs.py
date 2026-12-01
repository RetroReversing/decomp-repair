"""Generators for stored_float_zero_repairs (tests/module_diff.py), built from the module's own tests: a saved-zero word
reinterpreted as a float (`variants`), a stack vector's positive-zero component (`stack_word_variants`) and two linked zero-store
tails (`distinct_tail_variants`); each piece is broken now and then so both answers occur."""
from decomprepair import stored_float_zero_repairs as repair

FIELDS = ["*((f32 *) (((char *) arg0) + 0x44))", "*((float*)(((char*)arg0)+0x44))", "*((f32 *) (((char *) arg0) + 0x48))"]


def listing(rows):
    return "\n".join(f"/* {i*4:X} {0x80000000+i*4:08X} 00000000 */ {r}" for i, r in enumerate(rows))


def variants_args(rng):
    p = rng.random
    field = rng.choice(FIELDS)
    reg = rng.choice(["$s7", "$s6", "$s7"])
    base = rng.choice(["$s2", "$s3"])
    fp = rng.choice(["$f16", "$f18"])
    pre = rng.choice(["", "    if (state) goto tail;\n", "    foo();\n"])
    tail = "tail:\n" if "goto" in pre else ""
    reset = f"        {field} = 0.0f;" if p() < .9 else f"        if (state) {field} = 0.0f;"
    upd = rng.choice([f"{field} = (f32) (({field}) + 0.0f);", f"{field} = (f32)(({field})+0.0f);", f"{field} = 1.0f;"])
    stack = "    sp5C = 0.0f;\n" if p() < .9 else ""
    src = (f"void f(void *arg0, int state) {{\n    f32 sp5C;\n{pre}{stack}    switch (state) {{\n    case 5:\n{reset}\n        break;\n    }}\n{tail}    {upd}\n}}\n")
    if p() < .05:
        src = src.replace("arg0", "arg1")
    rows = ["addiu $sp, $sp, -0xf8", f"addu {base}, $a0, $zero" if p() < .93 else f"addu {base}, $a1, $zero",
            f"addu {reg}, $zero, $zero", f"sw {reg}, 0x5c($sp)",
            f"move {reg}, $zero" if p() < .93 else f"move {reg}, $v0", f"mtc1 {reg}, {fp}", f"add.s $f2, $f2, {fp}",
            f"swc1 $f2, 0x{rng.choice([0x44, 0x44, 0x40]):x}({base})"]
    if p() < .15:
        rows.insert(rng.randint(0, 6), "nop")
    asm = listing(rows) if p() < .97 else rng.choice(["", "nop"])
    return [src, "f" if p() < .95 else "g", asm if p() > .02 else None]


STACK_SOURCE = '''\
typedef struct { float x; float y; float z; } Vector;
void update(void *context) {
    union { unsigned int bits; float number; } zero;
    struct { Vector vector; } frame;
    zero.bits = (unsigned int)context & ~(unsigned int)context;
    fill(&frame.vector.x);
    frame.vector.y = zero.number;
    consume(&frame.vector.x);
    emit(frame.vector.z);
}
'''
STACK_ROWS = [
    (' ', 'jal fill', 'jal fill'),
    (' ', 'addiu $s0, $sp, 0x20', 'addiu $s0, $sp, 0x20'),
    (' ', 'move $a0, $s0', 'move $a0, $s0'),
    (' ', 'jal consume', 'jal consume'),
    ('r', 'sw $zero, 0x24($sp)', 'sw $s7, 0x24($sp)'),
]


def stack_args(rng):
    p = rng.random
    src = STACK_SOURCE
    zero = rng.choice(["zero.bits = (unsigned int)context & ~(unsigned int)context;"] * 5 + [
        "if (context) zero.bits = 0;", "zero.bits = 0x80000000U;", "zero.bits = 0; touch(&zero);", "zero.bits = 0;",
        "zero.bits = (u32)context & ~(u32)context;"])
    src = src.replace("zero.bits = (unsigned int)context & ~(unsigned int)context;", zero)
    for old, new, q in (("    consume(", "    receive(", .08), ("frame.vector.y =", "frame.vector.z =", .06), ("float z;", "float z; int extra;", .05),
                        ("consume(&frame.vector.x)", "consume(&frame.vector.y)", .06), ("zero.number;", "0.0f;", .15),
                        ("frame.vector.y =", "frame.vector.x =", .05)):
        if p() < q:
            src = src.replace(old, new)
    rows = [list(r) for r in STACK_ROWS]
    if p() < .1:
        rows = rows[1:3] + rows[-1:]
    if p() < .1:
        rows[-1][1] = "sw $zero, 0x28($sp)"
    if p() < .05 and len(rows) > 3:
        rows[3][1] = rows[3][2] = "jal other"
    if p() < .15:
        rows.insert(0, [" ", "nop", "nop"])
    if p() < .08:
        rows[-1][2] = rows[-1][1]
    header = rng.choice(["", "", "", "#define words something", "typedef float f32;"])
    return [src, "update" if p() < .95 else "x", [list(r) for r in rows], header, rng.choice([65536, 65536, 65536, len(src), 120])]


TAIL_SOURCE = '''\
void update(void *state, int arm) {
    if (arm == 2) {
        *((f32 *) (((char *) state) + 0x14)) = 0.0f;
        return;
    }
    if (arm == 3) goto clear_again;
    if (arm == 4) goto clear_again;
    return;
clear_again:
    *((f32 *) (((char *) state) + 0x14)) = 0.0f;
}
'''
TAIL_ROWS = [
    ('i', 'j update+0x20', 'j update+0x18'), (' ', 'nop', 'nop'),
    ('i', 'bc1f .L20', 'bc1f .L18'), *([(' ', 'nop', 'nop')] * 3),
    (' ', 'j update+0x2c', 'j update+0x2c'),
    (' ', 'sw $zero, 0x14($s0)', 'sw $zero, 0x14($s0)'),
    (' ', 'j update+0x2c', 'j update+0x2c'),
    (' ', 'sw $zero, 0x14($s0)', 'sw $zero, 0x14($s0)'),
    (' ', 'nop', 'nop'), (' ', 'jr $ra', 'jr $ra'), (' ', 'nop', 'nop'),
]


def tail_args(rng):
    p = rng.random
    src = TAIL_SOURCE
    for old, new, q in (("goto clear_again;", "return;", .08), ("= 0.0f;", "= -0.0f;", .06), ("0x14", "0x18", .06), ("(f32 *)", "(float *)", .1),
                        ("clear_again:\n", "clear_again: ", .1)):
        if p() < q:
            src = src.replace(old, new, 1 if old.startswith("goto") else -1)
    rows = [list(r) for r in TAIL_ROWS]
    if p() < .08:
        rows = [rows[0], *([[" ", "nop", "nop"]] * 5), *rows[6:]]
    if p() < .08:
        rows[9] = [" ", "sw $zero, 0x18($s0)", "sw $zero, 0x18($s0)"]
    if p() < .06:
        rows[0] = ["i", "j other+0x20", "j other+0x18"]
    if p() < .06:
        rows[2] = ["i", "bc1t .L20", "bc1f .L18"]
    if p() < .1:
        rows.insert(rng.randint(0, 3), [" ", "", "nop"])
    if p() < .05:
        rows[0] = ["i", "j update+0x21", "j update+0x18"]
    header = rng.choice(["", "", "typedef float f32;", "typedef int f32;", "#define repair_zero_field x"])
    return [src, "update" if p() < .95 else "x", [list(r) for r in rows], header, rng.choice([65536, 65536, 65536, len(src)])]


FUNCTIONS = {
    "stored_float_zero_repairs.variants": variants_args,
    "stored_float_zero_repairs.stack_word_variants": stack_args,
    "stored_float_zero_repairs.distinct_tail_variants": tail_args,
}
WRAPPERS = {
    "stored_float_zero_repairs.stack_word_variants": lambda s, n, r, h, m: repair.stack_word_variants(s, n, r, header=h, max_bytes=m),
    "stored_float_zero_repairs.distinct_tail_variants": lambda s, n, r, h, m: repair.distinct_tail_variants(s, n, r, header=h, max_bytes=m),
}
