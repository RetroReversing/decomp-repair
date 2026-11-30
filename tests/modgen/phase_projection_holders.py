"""Generators for phase_projection_holders (tests/module_diff.py): the module's own source and measured rows, mutated."""
from decomprepair import phase_projection_holders as repair

from . import common

SOURCE = '''
typedef float f32;

void apply_motion(void *actor, int mode, int still) {
    struct {
        f32 vector[3];
        volatile float scratch;
    } frame;
    f32 horizontal;
    f32 depth;
    f32 held;
    f32 magnitude;
    f32 gain;
    f32 center;
    f32 blended;
    f32 projected;
    f32 measured;
    f32 saved;
    f32 output;
    depth = 0.0f;
    horizontal = 0.0f;
    if (still != 0) {
        update(actor);
    }
    switch (mode) {
    case 0:
        held = sample(actor);
        magnitude = absolute(held);
        gain = 0.1f;
        center = 2.0f;
        blended = ((held - center) * gain) + center;
        projected = *((f32 *) (((char *) actor) + 12));
        if (projected < 0.2f && projected > -0.2f) {
            set_flag(actor);
        }
        horizontal = 0.0f + (projected * left_angle(actor));
        depth += (projected * right_angle(actor));
        *((f32 *) (((char *) actor) + 16)) = projected;
        measured = absolute(projected);
        if (probe(&frame.vector[0]) <= 0.01f) {
            saved = *((f32 *) (((char *) actor) + 24));
            frame.scratch = 0.0f;
            output = frame.scratch;
            restore(actor);
            *((f32 *) (((char *) actor) + 24)) = saved;
        } else {
            output = measured * 5.0f;
            frame.scratch = 0.0f;
            if (!(magnitude > frame.scratch)) {
                set_flag(actor);
            }
        }
        held = sample(actor);
        gain = 0.2f;
        use_values(held, gain, output, blended, horizontal);
        break;
    }
}
'''


def same(*instructions):
    return [[' ', op, op] for op in instructions]


ROWS = same('mul.s $f2, $f2, $f24') + [
    ['r', 'lwc1 $f26, 0xc($s1)', 'lwc1 $f20, 0xc($s1)'],
] + same('jal left_angle', 'nop') + [
    ['r', 'mul.s $f0, $f26, $f0', 'mul.s $f0, $f20, $f0'],
    ['r', 'mtc1 $s5, $f16', 'mtc1 $zero, $f24'],
] + same('jal right_angle', 'nop') + [
    ['r', 'mul.s $f0, $f26, $f0', 'mul.s $f0, $f20, $f0'],
] + same('jal absolute', 'nop') + [
    ['r', 'mov.s $f24, $f0', 'mov.s $f20, $f0'],
] + same('jal probe', *(['nop'] * 42)) + [
    ['|', 'mtc1 $zero, $f22', 'swc1 $f24, 0x24($sp)'],
    ['o', 'nop', 'lwc1 $f22, 0x24($sp)'],
] + same('jal restore', *(['nop'] * 20)) + [
    ['|', 'mtc1 $zero, $f0', 'swc1 $f24, 0x24($sp)'],
    ['o', 'nop', 'lwc1 $f0, 0x24($sp)'],
] + same('c.lt.s $f0, $f30')


SRC_EDITS = [("update(actor);", "observe(&frame);"), ("+ 12));", "+ 28));"), ("if (probe(", "if (different_probe("),
             ("held = sample(actor);\n        gain = 0.2f;", "observe(held);\n        gain = 0.2f;"), ("gain = 0.2f;", "observe(gain);\n        gain = 0.2f;"),
             ("restore(actor);", "restore(actor);\n            observe(gain);"), ("frame.scratch = 0.0f;", "frame.scratch = 0.0f;\n            observe(measured);"),
             ("horizontal = 0.0f;\n    if", "horizontal = -0.0f;\n    if"), ("    f32 projected;", "    volatile f32 projected;"),
             ("output = measured * 5.0f;", "output = measured * 5.0f;\n            observe(measured);"), ("output = measured * 5.0f;", "output = measured * 5.0f;\n            observe(&held);"),
             ("apply_motion", "other"), ("typedef float f32;", "typedef double f32;"), ("case 0:", "case 0:\n    again:"), ("depth = 0.0f;\n    horizontal = 0.0f;", "horizontal = 0.0f;\n    depth = 0.0f;"),
             ("5.0f", "5.5f"), ("(!(magnitude", "(!(measured"), ("left_angle", "right_angle"), ("0.2f && ", "0.2f || "), ("held = sample(actor);\n        magnitude", "held = sample(actor);\n        held = held;\n        magnitude"),
             ("    switch (mode) {", "    if (mode) {"), ("f32 output;", "f32 output;\n    f32 extra;"), ("blended = ((held - center) * gain) + center;", "blended = ((held - center) * gain) + gain;"),
             ("update(actor);\n    }\n", "update(actor);\n    }\n    if (still != 0) {\n        update(actor);\n    }\n"),
             ("volatile float scratch;", "volatile float scratch;\n        volatile float other;"), ("0.0f + (projected", "0.0F + (projected"), ("measured = absolute(projected);", "measured = absolute(held);")]
ROW_EDITS = [("jal left_angle", "jal other"), ("$f26", "$f22"), ("$f20", "$f21"), ("0xc($s1)", "0x10($s1)"), ("mtc1 $s5, $f16", "mtc1 $s5, $f17"), ("mtc1 $zero, $f24", "mtc1 $zero, $f20"),
             ("mov.s $f24, $f0", "mov.s $f26, $f0"), ("jal probe", "jal other"), ("0x24($sp)", "0x28($sp)"), ("mtc1 $zero, $f22", "mtc1 $zero, $f0"), ("jal absolute", "jal left_angle"),
             ("mul.s $f2, $f2, $f24", "mul.s $f2, $f2, $f20"), ("lwc1 $f22, 0x24($sp)", "lwc1 $f23, 0x24($sp)"), ("c.lt.s", "c.le.s")]
HEADERS = ["", "", "", "", "", "#define f32 double", "#pragma STDC FENV_ACCESS ON", "typedef float f32;", "#include <a.h>"]


def args(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS)
    rows = [[common.mutate(rng, x, ROW_EDITS, rounds=(0, 0, 0, 0, 1)) if x else x for x in r] for r in ROWS]
    if rng.random() < .08:
        rows = [r for r in rows if rng.random() < .97]
    if rng.random() < .05:
        rng.shuffle(rows)
    if rng.random() < .03:
        rows = rows[1:]
    return [src, rng.choice(["apply_motion"] * 9 + ["nope"]), rows, rng.choice(HEADERS), rng.choice([65536] * 8 + [90, 1500, 2300])]


def run(source, name, rows, header, max_bytes):
    return repair.variants(source, name, [tuple(r) for r in rows], header=header, max_bytes=max_bytes)


FUNCTIONS = {"phase_projection_holders.variants": args}
WRAPPERS = {"phase_projection_holders.variants": run}
