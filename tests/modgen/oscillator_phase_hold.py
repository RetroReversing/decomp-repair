"""Generators for oscillator_phase_hold: the module tests' two m2c drafts (axis reuse across an input call, saved product holder) with their
measured rows, mutated (statements, registers, scopes, macros, escapes) and with edited rows."""
from . import common

C = common.test_constants("oscillator_phase_hold")
SOURCE, PRODUCT_SOURCE = C["SOURCE"], C["PRODUCT_SOURCE"]
OPS = ['swc1 $f24, %lo(axis_z)($at)', 'jal poll', 'addiu $a2, $zero, 2', 'mtc1 $s2, $f16', 'nop', 'add.s $f16, $f16, $f26', 'mfc1 $s2, $f16',
       'mtc1 $s3, $f16', 'nop', 'add.s $f16, $f16, $f24', 'mfc1 $s3, $f16']
ROWS = [("r", op, "") for op in OPS]
PRODUCT_OPS = ['jal wave', 'nop', 'mul.s $f0, $f0, $f22', 'mul.s $f24, $f20, $f0', 'swc1 $f24, %lo(axis_z)($at)', 'jal poll', 'addiu $a2, $zero, 5',
               'mtc1 $s2, $f16', 'nop', 'add.s $f16, $f16, $f24', 'mfc1 $s2, $f16']
PRODUCT_ROWS = [("r" if "$f24" in op else " ", op, op.replace("$f24", "$f20")) for op in PRODUCT_OPS]
PRODUCT_ROWS += [(" ", op, op) for op in ['addiu $a1, $zero, 2', 'jal poll', 'addiu $a2, $zero, 3', 'lui $at, 0x3f00', 'ori $at, $at, 0', 'mtc1 $at, $f6', 'nop',
                                           'mul.s $f24, $f0, $f6', *(['nop'] * 10)]]

SRC_EDITS = [("poll(device, 1, 2)", "poll(device, carry_x, 2)"), ("update_position(record);", "before(&carry_z);"), ("axis_x = *record;", "axis_x += *record;"),
             ("extern f32 axis_z;", "extern float axis_z;"), ("extern f32 axis_z;\n", ""), ("0.01f", "0.01"), ("carry_x += axis_x;", "carry_x += axis_x; carry_x += 1.0f;"),
             ("wave(phase) * 0.1f", "wave(phase) * 0.1"), ("drive * (wave(phase) * 0.1f)", "drive * wave(phase)"), ("f32 old;", "volatile f32 old;"), ("f32 sense;", "f32 sense, other;"),
             ("carry_z += axis_z;", "carry_z += axis_z + 1.0f;"), ("*axis_x_out = axis_x;", "*axis_x_out = axis_x + 1.0f;"), ("update_position(record);", "// c\n    update_position(record);"),
             ("sense = poll", "{ sense = poll"), ("*record = filtered;", "*record = filtered;\n    goto end;"), ("carry_x = 0.0f;", "carry_x = 0.0f; repair_axis_z = 1.0f;"),
             ("report(carry_x, carry_z, axis_x);", "report(carry_x, carry_z, axis_x);\nlabel: ;"), ("phase += 0.01f;", "phase += 0.5f;"), ("carry_z += axis_z;", "return;\n    carry_z += axis_z;"),
             ("old = *record;", "old = *record; /* x */"), ("f32 carry_z;\n", ""), ("axis_z = drive", "axis_z = other"), ("(sense * 4.0f)", "(sense * 4)")]
PRODUCT_EDITS = [(" * 0.5f;", " * 0.25f;"), ("report(carry_x, carry_z, input);", "escape(&product);"), ("report(carry_x, carry_z, input);", "report(holder);"), ("f32 holder;\n", ""),
                 ("carry_z += product;", "carry_z += product + 1.0f;"), ("axis_z = product;", "axis_z = product;\n    product = 1.0f;"), ("poll(slot, 2, 3)", "poll(slot, 3, 3)"),
                 ("f32 product;", "float product;"), ("holder = poll", "holder = other"), ("report(holder);", ""), ("f32 holder;", "volatile f32 holder;"), ("wave(phase * 3.0f)", "wave(phase * 3)"),
                 ("product = drive", "product = other"), ("carry_x += axis_x;", "carry_x += axis_x;\n    carry_x += product;"), ("input = poll", "{ input = poll"),
                 ("extern f32 phase;", "typedef double f32;\nextern f32 phase;"), ("axis_z = product;", "axis_z = holder;"), ("0.5f", "0.50f"), ("0.5f", "5f")]
HEADERS = [""] * 10 + ["#define poll(a,b,c) opaque(a,b,c)", "#define holder h", "#define product p", "typedef volatile f32 x;", "#define axis_x a", "extern f32 repair_axis_z;"]


def edit_rows(rng, rows):
    rows = [list(r) for r in rows]
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        k = rng.random()
        i = rng.randrange(len(rows))
        if k < .15:
            del rows[i]
        elif k < .35:
            rows[i][1] = rows[i][1].replace("$f24", "$f20").replace("$f26", "$f24")
        elif k < .45:
            rows[i][1] = rows[i][1].replace("$s2", "$s3").replace("$f16", "$f18")
        elif k < .55:
            rows[i][1] = rows[i][1].replace("jal poll", "jal other").replace("jal wave", "jal poll")
        elif k < .65:
            rows[i][0] = " " if rows[i][0] != " " else "r"
        elif k < .75:
            rows[i][2] = rows[i][2].replace("$f20", "$f24").replace("$f24", "$f22") if rng.random() < .5 else rows[i][2] + "x"
        elif k < .85:
            rows.insert(i, ["", "", ""])
        elif k < .92:
            rows[i], rows[(i + 1) % len(rows)] = rows[(i + 1) % len(rows)], rows[i]
        else:
            rows[i][1] = rows[i][1].replace("mul.s", "add.s").replace("mfc1", "mtc1")
    return rows or [["r", "nop", ""]]


def variants_args(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, "update" if rng.random() < .97 else "other", edit_rows(rng, ROWS), rng.choice(HEADERS)]


def product_args(rng):
    src = common.mutate(rng, PRODUCT_SOURCE, PRODUCT_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, "update" if rng.random() < .97 else "other", edit_rows(rng, PRODUCT_ROWS), rng.choice(HEADERS)]


def wrap(name):
    def run(source, name_, rows, header):
        from decomprepair import oscillator_phase_hold as m
        return getattr(m, name)(source, name_, [tuple(r) for r in rows], header=header)
    return run


variants_args.python = wrap("variants")
product_args.python = wrap("product_variants")
FUNCTIONS = {"oscillator_phase_hold.variants": variants_args, "oscillator_phase_hold.product_variants": product_args}
