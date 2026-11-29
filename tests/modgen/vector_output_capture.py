"""Generators for vector_output_capture: the module's test source (a three-float output read after a call, a following store) and its
target assembly (`jal load; addiu $a0,$sp,N; lwc1 x3; store`) in spimdisasm line form, plus the ordered-snapshot rows with
the link load before the vector loads; random mutations of both so the repair fires and declines."""
import random
from modgen.common import mutate

SOURCE = '''
void f(void *context) {
    struct { f32 vector[3]; } frame;
    f32 x;
    f32 y;
    f32 z;
    load(frame.vector, 3);
    *((float *) context) = 0.0f;
    x = frame.vector[0];
    y = frame.vector[1];
    z = frame.vector[2];
    use(x, y, z);
}
'''
ROWS = ['jal load', 'addiu $a0, $sp, 0x20', 'lwc1 $f0, 0x20($sp)', 'lwc1 $f2, 0x24($sp)', 'lwc1 $f4, 0x28($sp)', 'lw $v1, 0x68($s2)',
        'sw $zero, 0x34($v1)', 'add.s $f0, $f0, $f2']
ORDER_SOURCE = SOURCE.replace('    *((float *) context) = 0.0f;\n', '', 1).replace('    f32 x;', '    void *record;\n    f32 x;').replace(
    '    use(x, y, z);', '    record = *((void **) (((char *) context) + 0x68));\n    *((float *) (((char *) record) + 0x34)) = 0.0f;\n    use(x, y, z);')
ORDER_ROWS = [(' ', ROWS[0], ROWS[0]), (' ', ROWS[1], ROWS[1]), ('o', '', ROWS[5]), *((' ', r, r) for r in ROWS[2:5]), ('o', ROWS[5], ''),
              *((' ', r, r) for r in ROWS[6:])]

SRC_EDITS = [("saved = frame.vector;", ), ("frame.vector[1] = 2.0f;", )]
SRC_MUT = [("load(frame.vector, 3);", "saved = frame.vector;\n    load(frame.vector, 3);"), ("load(frame.vector, 3);", "saved = &frame;\n    load(frame.vector, 3);"),
           ("load(frame.vector, 3);", "frame.vector[1] = 2.0f;\n    load(frame.vector, 3);"), ("struct { f32 vector[3]; } frame;", "f32 vector[3];"),
           ("y = frame.vector[1];", "x = frame.vector[1];"), ("y = frame.vector[1];", "y = frame.vector[2];"), ("y = frame.vector[1];", "other();\n    y = frame.vector[1];"),
           ("context) + 0x68", "context) + 0x64"), ("f32 z;", "float z;"), ("z = frame.vector[2];", "z += frame.vector[2];"), ("use(x, y, z);", "use(x, y, z); load(frame.vector, 3);"),
           ("x = frame.vector[0];", "x = frame.vector[0] + 1;"), ("*((float *) context)", "context"), ("void f", "int f")]


def src_variant(rng, src):
    src = mutate(rng, src, SRC_MUT, rounds=(0, 0, 0, 1, 1, 2))
    if "} frame;" not in src:
        src = src.replace("frame.vector", "vector")
    return src


def asm_text(rows):
    return '\n'.join(f'/* {i*4:06X} {0x80000000+i*4:08X} 00000000 */ {op}' for i, op in enumerate(rows))


def rows_variant(rng, rows):
    rows = list(rows)
    r = rng.random()
    if r < .1:
        del rows[rng.randrange(len(rows))]
    elif r < .2 and len(rows) > 6:
        rows[3], rows[6] = rows[6], rows[3]
    elif r < .25:
        rows[1] = rows[1].replace("0x20", "0x30")
    elif r < .3:
        rows.insert(rng.randrange(len(rows)), "nop")
    elif r < .35:
        rows[6] = "bne $v1, $zero, 0x10"
    return rows


def variants_args(rng):
    src = src_variant(rng, SOURCE)
    rows = rows_variant(rng, ROWS)
    asm = asm_text(rows)
    if rng.random() < .03:
        asm = asm.replace("jal", "j")
    return [src, "f" if rng.random() < .97 else "g", asm]


def ordered_args(rng):
    src = src_variant(rng, ORDER_SOURCE)
    rows = list(ORDER_ROWS)
    r = rng.random()
    if r < .1:
        rows = [(m, t, c.replace("lw $v1,", "lw $v0,")) for m, t, c in rows]
    elif r < .2:
        rows = rows[:4] + rows[5:]
    elif r < .3:
        rows = rows + [(' ', x, x) for x in ROWS]
    elif r < .4:
        rows = [(' ', x, x) for x in ROWS]
    elif r < .45:
        rows = [(m, t.replace("0x68", "0x6c"), c) for m, t, c in rows]
    elif r < .5:
        rows = [(m, t.replace("$v1", "$v0"), c) if "sw" in t else (m, t, c) for m, t, c in rows]
    return [src, "f", [list(x) for x in rows]]


FUNCTIONS = {"vector_output_capture.variants": variants_args, "vector_output_capture.ordered_snapshot_variants": ordered_args}
