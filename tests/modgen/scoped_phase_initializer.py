"""Generators for scoped_phase_initializer (tests/module_diff.py): the module's own sources and measured rows, mutated."""
from decomprepair import scoped_phase_initializer as repair

from . import common

SOURCE = '''
typedef float f32;
typedef unsigned char u8;

void update(void *actor, int active) {
    f32 accumulated;
    f32 depth;
    f32 vertical;
    u8 count;
    struct { f32 speed; } frame;
    struct { f32 zero; } start;
    int state;
    if (active) goto moving;
    goto stationary;
moving:
    start.zero = 0.0f;
    frame.speed = 0.0f;
    heading = 0.0f;
    depth = start.zero;
    prepare(actor);
    vertical = 0.0f;
    if (airborne != 0) {
        adjust(actor);
    }
    accumulated = 0.0f;
    count = *((u8 *) (((char *) actor) + 0x18));
    if (count != 0) {
        *((u8 *) (((char *) actor) + 0x18)) = (u8) (count - 1);
    }
    state = read_state(actor);
    switch (state) {
    case 1:
        accumulated += 1.0f;
        break;
    default:
        break;
    }
    record(accumulated, depth, vertical);
    goto complete;
stationary:
    stop_motion(actor);
complete:
    done(actor);
}
'''


def same(*ops):
    return [[' ', op, op] for op in ops]


ROWS = same(*(['nop'] * 6), 'jal prepare', 'move $a0, $s2', 'lui $v0, %hi(airborne)', 'lbu $v0, %lo(airborne)($v0)') + [
    ['<', 'move $fp, $s7', ''],
    ['i', 'beqz $v0, 0x64', 'beqz $v0, 0x60'],
] + same(*(['nop'] * 11), 'lbu $v0, 0x18($s1)') + [
    ['|', 'beqz $v0, 0x80 [bytes 10400002]', 'beqz $v0, 0x80 [bytes 10400003]'],
    ['>', '', 'move $s5, $zero'],
] + same('addiu $v0, $v0, -1', 'sb $v0, 0x18($s1)')
SRC_EDITS = [("if (airborne", "if (grounded"), ("0x18));", "0x19));"), ("goto stationary;", "goto bypass;"), ("    accumulated =", "bypass:\n    accumulated ="),
             ("    state = read_state(actor);", "    case 7: state = read_state(actor);"), ("    prepare(actor);", "    prepare(&accumulated);"),
             ("    stop_motion(actor);", "    stop_motion(accumulated);"), ("    adjust(actor);", "    adjust(accumulated);"), ("    f32 accumulated;", "    volatile f32 accumulated;"),
             ("update", "other"), ("typedef float f32;", "typedef double f32;"), ("typedef float f32;", "typedef  float   f32;"), ("    f32 accumulated;\n", "    f32 accumulated;\n    f32 accumulated2;\n"),
             ("    goto complete;", "    goto stationary;"), ("moving:", "moving: ;"), ("    heading = 0.0f;\n", "    heading = 0.0f;\n    ;\n"), ("accumulated += 1.0f", "other += 1.0f"),
             ("    f32 accumulated;\n", ""), ("record(accumulated", "record(depth"), ("0.0f;\n    count", "0.0F;\n    count"), ("switch (state)", "if (state)")]
ROW_EDITS = [("jal prepare", "jal other"), ("0x18($s1)", "0x19($s1)"), ("move $s5, $zero", "move $s5, $s4"), ("beqz $v0, 0x80 [bytes 10400002]", "beqz $v0, 0x80 [bytes 10400003]"),
             ("addiu $v0, $v0, -1", "addiu $v0, $v0, -2"), ("lbu $v0, %lo(airborne)($v0)", "lbu $v0, %lo(grounded)($v0)")]
HEADERS = ["", "", "", "", "", "#define accumulated symbol", "#define u8 unsigned char", "#pragma STDC FENV_ACCESS ON", "#include <a.h>"]

SHARED_SOURCE = '''
extern float heading;
void update(void *p) {
    union { unsigned int bits; float number; } reset;
    struct { volatile float speed; } frame;
    float depth;
    float vertical;
    reset.bits = (unsigned int)p & ~(unsigned int)p;
    frame.speed = reset.number;
    heading = 0.0f;
    {
        float horizontal = 0.0f;
        depth = reset.number;
        prepare(p);
        vertical = 0.0f;
        if (active) {
            record(horizontal, depth, vertical);
        }
    }
}
'''
SHARED_ROWS = [
    *same('move $s7, $zero', 'sw $s7, 0x3c($sp)', 'lui $at, %hi(heading)'),
    ['r', 'sw $s7, %lo(heading)($at)', 'sw $zero, %lo(heading)($at)'],
    *same('jal prepare'),
    ['r', 'move $s6, $s7', 'move $s5, $zero'],
]
SHARED_EDITS = [("reset.bits = (unsigned int)p & ~(unsigned int)p;", "reset.bits = input;"), ("extern float heading;", "extern volatile float heading;"), ("    float depth;", "    volatile float depth;"),
                ("    reset.bits", "    escape(&depth);\n    reset.bits"), ("    reset.bits", "    escape(&reset);\n    reset.bits"), ("unsigned int bits", "u32 bits"),
                ("(unsigned int)p &", "(u32)p &"), ("void *p", "int p"), ("void *p", "void * p, int q"), ("float horizontal", "f32 horizontal"), ("extern float", "extern f32"),
                ("update", "other"), ("float vertical;", "float vertical;\n    float carry;"), ("        depth = reset.number;", "        depth = reset.number;\n        depth = reset.number;"),
                ("prepare(p)", "prepare(q)"), ("heading = 0.0f;", "heading = 1.0f;"), ("{\n        float", "{\n        int z;\n        float")]
SHARED_ROW_EDITS = [("$s7", "$s6"), ("heading", "other"), ("jal prepare", "jal other"), ("move $s6, $s7", "move $s6, $s5"), ("move $s5, $zero", "move $s5, $s4"),
                    ("sw $zero, %lo(heading)($at)", "sw $s7, %lo(heading)($at)"), ("$fp", "$s1")]


def rows_of(rng, rows, edits):
    out = [[common.mutate(rng, x, edits, rounds=(0, 0, 0, 0, 1)) if x else x for x in r] for r in rows]
    if rng.random() < .08:
        out = [r for r in out if rng.random() < .93]
    if rng.random() < .04:
        rng.shuffle(out)
    return out


def args(rng):
    return [common.mutate(rng, SOURCE, SRC_EDITS), rng.choice(["update"] * 9 + ["nope"]), rows_of(rng, ROWS, ROW_EDITS),
            rng.choice(HEADERS), rng.choice([65536] * 8 + [64, 700, 1200])]


def shared(rng):
    return [common.mutate(rng, SHARED_SOURCE, SHARED_EDITS), rng.choice(["update"] * 9 + ["nope"]), rows_of(rng, SHARED_ROWS, SHARED_ROW_EDITS),
            rng.choice(HEADERS[:6] + ["typedef int float32;"])]


def run(source, name, rows, header, max_bytes):
    return repair.variants(source, name, [tuple(r) for r in rows], header=header, max_bytes=max_bytes)


def run_shared(source, name, rows, header):
    return repair.shared_zero_variants(source, name, [tuple(r) for r in rows], header=header)


FUNCTIONS = {"scoped_phase_initializer.variants": args, "scoped_phase_initializer.shared_zero_variants": shared}
WRAPPERS = {"scoped_phase_initializer.variants": run, "scoped_phase_initializer.shared_zero_variants": run_shared}
