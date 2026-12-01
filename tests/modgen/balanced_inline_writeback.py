"""Generators for balanced_inline_writeback: the module's own test source and measured rows, mutated so each check fires or not."""
from decomprepair import balanced_inline_writeback as _m

SOURCE = '''
typedef signed char s8;
typedef float f32;
extern f32 heading_delta;

inline static s8 byte_at(char *data, int offset) {
    return *((s8 *) (data + offset));
}

void write_motion(void *actor, void *state) {
    struct { volatile float speed; } frame;
    union { unsigned int word; f32 number; } roll;
    unsigned char remaining;
    f32 x, y, z, heading, speed, pitch;
    f32 delta_x;
    f32 delta_y;
    f32 delta_z;
    delta_x = 0.5f;
    delta_y = 0.7f;
    delta_z = 0.9f;
    frame.speed = 0.0f;
    roll.word = 0;
    remaining = byte_at((char *) state, 0x15);
    if (remaining != 0) {
        *((s8 *) (((char *) state) + 0x15)) = (s8) (remaining - 1);
    } else {
        update(state);
    }
    x = (f32) ((*((f32 *) (((char *) actor) + 0x10))) + delta_x);
    heading = (f32) ((*((f32 *) (((char *) actor) + 0x20))) + heading_delta);
    y = (f32) ((*((f32 *) (((char *) actor) + 0x14))) + delta_y);
    z = (f32) ((*((f32 *) (((char *) actor) + 0x18))) + delta_z);
    speed = (f32) ((*((f32 *) (((char *) actor) + 0x1C))) + frame.speed);
    pitch = (f32) ((*((f32 *) (((char *) actor) + 0x24))) + roll.number);
    *((f32 *) (((char *) actor) + 0x10)) = x;
    *((f32 *) (((char *) actor) + 0x20)) = heading;
    *((f32 *) (((char *) actor) + 0x14)) = y;
    *((f32 *) (((char *) actor) + 0x18)) = z;
    *((f32 *) (((char *) actor) + 0x1C)) = speed;
    *((f32 *) (((char *) actor) + 0x24)) = pitch;
}
'''


def same(*ops):
    return [[' ', op, op] for op in ops]


COUNTDOWN = same('lb $v0, 0x15($s1)', 'beqz $v0, 0x74') + [
    ['<', 'move $v1, $v0', ''],
    ['r', 'addiu $v0, $v1, -1', 'addiu $v0, $v0, -1'],
] + same('j write_motion+0x88', 'sb $v0, 0x15($s1)')
ROWS = COUNTDOWN + same(*(['nop'] * 36), 'jal prepare_motion', 'nop',
                        'lwc1 $f12, 0x10($s2)', 'lwc1 $f6, 0x20($s2)', 'lwc1 $f8, 0x14($s2)',
                        'lwc1 $f10, 0x18($s2)', 'lwc1 $f4, 0x1c($s2)', 'lwc1 $f2, 0x24($s2)',
                        'mtc1 $s7, $f16') + [
    ['>', '', 'nop'],
    ['>', '', 'add.s $f2, $f2, $f16'],
] + same('swc1 $f12, 0x10($s2)', 'swc1 $f8, 0x14($s2)') + [
    ['<', 'add.s $f2, $f2, $f16', ''],
] + same('swc1 $f6, 0x20($s2)', 'swc1 $f10, 0x18($s2)', 'swc1 $f4, 0x1c($s2)',
         'j write_motion+0x184', 'swc1 $f2, 0x24($s2)', *(['nop'] * 9))

SRC_MUT = [
    ('f32 delta_x;', 'double delta_x;'), ('extern f32 heading_delta;', 'extern double heading_delta;'), ('volatile float speed;', 'volatile double speed;'),
    ('f32 number;', 'double number;'), (')) = x;', ')) = heading;'), ('remaining - 1', 'remaining - 2'), ('signed char s8', 'unsigned char s8'),
    ('f32 x,', 'volatile f32 x,'), ('0x15', '0x16'), ('unsigned char remaining', 'int remaining'), ('unsigned char remaining', 'u8 remaining'),
    ('inline static s8', 'static inline s8'), ('+ delta_y', '+ delta_x'), ('0x1C', '0x1D'), ('f32 x, y, z', 'f32 x, z'), ('speed = (f32)', 'speed = 1 + (f32)'),
    ('0x10', '0x011'), ('extern f32 heading_delta;', 'extern volatile f32 heading_delta;'), ('+ heading_delta', '+ 1.0f'), ('frame.speed)', 'frame . speed)'),
    ('x = (f32)', 'x = x + (f32)'), ('f32 delta_y;', 'f32 delta_y; f32 delta_x;'), ('} else {\n        update(state);\n    }', '}'),
]
HEADERS = [""] * 14 + ["#define delta_x 0.5f", "#define f32 float", "#pragma STDC FENV_ACCESS ON", "typedef double f32;", "typedef unsigned char s8;", "#include <x.h>",
                       "#define unrelated 1", "typedef float f32;"]


def mutate_rows(rng, rows):
    rows = [list(r) for r in rows]
    for _ in range(rng.choice([0] * 8 + [1, 1, 2])):
        k = rng.random()
        i = rng.randrange(len(rows))
        mark, left, right = rows[i]
        if k < .2:
            del rows[i]
        elif k < .35:
            rows[i] = [mark, left.replace("0x15", "0x16").replace("0x24", "0x28", 1), right]
        elif k < .5:
            rows[i] = [mark, left, right.replace("$f2", "$f4", 1)]
        elif k < .6:
            rows[i] = [mark, "", right]
        elif k < .7:
            rows[i] = [mark, left, ""]
        elif k < .8:
            rows[i] = [mark, left.replace("$s2", "$sp"), right]
        elif k < .9:
            rows.insert(i, [" ", "nop", "nop"])
        else:
            rows[i], rows[(i + 1) % len(rows)] = rows[(i + 1) % len(rows)], rows[i]
    return rows


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0] * 6 + [1, 1, 2])):
        old, new = rng.choice(SRC_MUT)
        src = src.replace(old, new, 1)
    out = [src, "write_motion" if rng.random() < .97 else "other", mutate_rows(rng, ROWS), rng.choice(HEADERS)]
    if rng.random() < .1:
        out.append(rng.choice([len(src) - 1, 65536, 100000, len(src) + 300, len(src) + 700]))
    return out


FUNCTIONS = {"balanced_inline_writeback.variants": args}
WRAPPERS = {"balanced_inline_writeback.variants":
            lambda s, n, r, h, m=65536: _m.variants(s, n, [tuple(x) for x in r], header=h, max_bytes=m)}
