"""Generators for balanced_switch_tail: the module's own test source and measured rows (shared case tail, saved float copies, deferred index), mutated."""
from decomprepair import balanced_switch_tail as _m

SOURCE = """
void drive(void *actor, int state, s32 ok)
{
    f32 var_fs2;
    f32 raw_a;
    f32 raw_b;
    f32 raw_c;
    s32 mode;
    s32 index;
    mode = 2;
    index = mode * 2;
    if (ok || ((index = mode * 2, measure(actor)) > 0.1f))
    {
      update(actor, index);
    }
    raw_a = input(actor, 2, 3);
    var_fs2 = (raw_a * raw_a) * 1.5f;
    report(raw_a, var_fs2);
    raw_b = input(actor, 2, 3);
    var_fs2 = raw_b * raw_b;
    report(raw_b, var_fs2);
    raw_c = input(actor, 0, 1);
    var_fs2 = raw_c * 0.2f;
    report(raw_c, var_fs2);
    switch (state) {
      case 4:
        step(actor);
        *((f32 *) ((char *) actor + 20)) = 0.0f;
        *((u8 *) ((char *) actor + 36)) = 2;
        if (finish(actor) == 0) {
          flush(actor);
        }
        break;
      case 3:
        reset(actor);
        *((f32 *) ((char *) actor + 20)) = 0.0f;
        *((u8 *) ((char *) actor + 36)) = 2;
        if (finish(actor) == 0) {
          flush(actor);
        }
        break;
    }
}
"""


def identical(ops):
    return [(' ', op, op) for op in ops]


ROWS = [
    (' ', 'bnez $v0, .Lload', 'bnez $v0, .Lload'),
    ('r', 'sll $v0, $s0, 1', 'sll $s3, $s0, 1'),
    *identical(['jal measure', 'nop', 'bc1f .Ldone']),
    ('<', 'sll $v0, $s0, 1', ''),
    *identical(['addiu $a1, $zero, 2', 'jal input', 'addiu $a2, $zero, 3']),
    ('<', 'mov.s $f24, $f0', ''),
    *identical(['mul.s $f0, $f24, $f24']),
    ('<', 'mov.s $f22, $f24', ''),
    *identical(['move $a1, $zero', 'jal input', 'addiu $a2, $zero, 1']),
    ('<', 'mov.s $f24, $f0', ''),
    ('<', 'mov.s $f22, $f24', ''),
    *identical(['nop', 'nop', 'nop', 'nop', 'nop', 'nop', 'nop', 'nop']),
    ('i', 'j .Ltail', 'j .Ltail2'),
    ('>', '', 'sw $zero, 20($s1)'),
    ('>', '', 'sb $v0, 36($s1)'),
    *identical(['move $a0, $s2', 'jal reset', 'move $a0, $s2', 'addiu $v0, $zero, 2',
                'sw $zero, 20($s1)', 'jal finish', 'sb $v0, 36($s1)']),
]
SRC_MUT = [
    ("    mode = 2;", "    mode = other();"), ("        reset(actor);", "        reset(actor);\n        step(actor);"), ("report(raw_a, var_fs2);", "report(&raw_a, var_fs2);"),
    ("case 3:", "case 0x3:"), ("case 3:", "case 007:"), ("case 3:", "case N:"), ("index * 2", "index * 3"), ("mode * 2", "mode * 4"), ("mode = 2;", "mode = 40000;"),
    ("f32 raw_c;", "float raw_c;"), ("s32 index;", "int index;"), ("s32 index;", "u32 index;"), ("var_fs2 = raw_c * 0.2f;", "var_fs2 = raw_c * raw_c;"),
    ("input(actor, 2, 3);\n    var_fs2 = raw_b", "input(actor, 2, 4);\n    var_fs2 = raw_b"), ("if (ok ||", "if (ok |"), ("+ 20", "+ 24"), ("+ 36", "+ 20"), ("break;\n      case 3", "      case 3"),
    ("      update(actor, index);", "      update(actor, index);\n      index = 1;"), ("raw_a = input", "// c\n    raw_a = input"), ("*((u8 *) ((char *) actor + 36)) = 2;", "/* x */ *((u8 *) ((char *) actor + 36)) = 2;"),
    ("    switch (state) {", "    goto done;\n    switch (state) {"), ("var_fs2 = (raw_a", "var_fs2 = ( raw_a"), ("switch (state) {", "switch (state)\n    {"), ("f32 var_fs2;", "f32 var_fs2;\n    f32 temp_fs3;"),
    ("var_fs2 = raw_b * raw_b;", "temp_fs3 = raw_b * raw_b;"), ("void drive(void *actor, int state, s32 ok)\n{", "void drive(void *actor, int state, s32 ok)\n{\n    asm(\"nop\");"),
]
HEADERS = [""] * 12 + ["#define finish(actor) consume(actor)", "#define var_fs2 x", "typedef volatile f32 f32;", "typedef volatile s32 s32;"]


def mutate_rows(rng, rows):
    rows = [tuple(r) for r in rows]
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        k = rng.random()
        i = rng.randrange(len(rows))
        mark, left, right = rows[i]
        if k < .3:
            del rows[i]
        elif k < .4:
            rows[i] = (mark, left.replace("$f22", "$f20").replace("$s0, 1", "$s0, 7"), right)
        elif k < .5:
            rows[i] = (mark, left.replace("20(", "24(").replace("jal finish", "jal other").replace("jal reset", "jal prefix"), right.replace("20(", "24("))
        elif k < .6:
            rows[i] = (mark, left.replace("$zero, 2", "$zero, 0x2").replace("$zero, 3", "$zero, 007"), right.replace("$zero, 3", "$zero, 007"))
        elif k < .7:
            rows[i] = (' ' if mark != ' ' else 'r', left, right)
        elif k < .8:
            rows[i] = (mark, "", right) if rng.random() < .5 else (mark, left, "")
        elif k < .9:
            rows[i:i] = [rows[i]]
        else:
            rows[i], rows[(i + 1) % len(rows)] = rows[(i + 1) % len(rows)], rows[i]
        if not rows:
            rows = [("r", "nop", "nop")]
    return rows


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(SRC_MUT)
        src = src.replace(old, new, 1)
    return [src, "drive" if rng.random() < .97 else "other", [list(r) for r in mutate_rows(rng, ROWS)], rng.choice(HEADERS)]


FUNCTIONS = {"balanced_switch_tail.variants": args}
WRAPPERS = {"balanced_switch_tail.variants": lambda s, n, r, h: _m.variants(s, n, r, header=h)}
