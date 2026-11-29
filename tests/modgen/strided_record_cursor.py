"""Generators for strided_record_cursor: the module's m2c-style pool search (two `char *` cursors stepped by the same stride, M2C_FIELD
and cast reads, a `goto` loop with a counted exit) with random strides, offsets and mutations so the record, the loop form and the
declines (unequal steps, fields past the stride, stray uses) all occur."""
from modgen.common import mutate

SAVED = '''#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern s16 *gPool;

s16 *f(void *arg0, s32 arg1) {
    char *var_far;
    char *var_cur;
    s16 *var_v0;
    s32 var_i;

    var_cur = gPool;
    var_i = 0;
    var_far = var_cur + 0x20;
loop_1:
    if (M2C_FIELD(var_far, s32 *, 0x8) != arg1) {
        if (var_cur != arg0) {
            var_v0 = var_cur;
            if (M2C_FIELD(arg0, s32 *, 0x28) == *(s16 *)var_cur) {
                M2C_FIELD(var_far, s32 *, -4) += M2C_FIELD(arg0, u16 *, 0x10);
                return var_cur;
            }
            return var_v0;
        }
    }
    var_i += 1;
    var_far += 0x30;
    var_cur += 0x30;
    if (var_i >= 0x40) {
        goto block_2;
    }
    goto loop_1;
block_2:
    var_v0 = NULL;
    return var_v0;
}
'''
SIMPLE = '''void g(char *base, s32 n) {
    char *a;
    char *b;
    s32 i;
    a = base;
    b = a + 8;
    i = 0;
    do {
        use(*(s32 *)a, *(s16 *)(a + 4), *(u8 *)(b + 6), M2C_FIELD(b, s32 *, 0x0));
        a += 0x10;
        b += 0x10;
        i += 1;
    } while (i < n);
}
'''
MUT = [("var_i += 1;", "var_i += var_cur[1];"), ("s32 *, 0x8)", "s32 *, 0x40)"), ("var_far += 0x30;", "var_far += 0x34;"), ("0x30", "0x2c"), ("0x20", "0x28"),
       ("var_cur != arg0", "var_cur != 0"), ("return var_cur;", "return var_cur + 4;"), ("goto block_2;", "break;"), ("goto loop_1;", "goto loop_2;"),
       ("block_2:", "block_2: var_i = 0;"), ("s32 *, 0x8)", "s32 *, 0x9)"), ("var_v0 = NULL;", "var_v0 = var_cur;"), ("u16 *, 0x10", "u8 *, 0x10"), ("s16 *)var_cur", "s32 *)var_cur"),
       ("char *var_far;", "unsigned char *var_far;"), ("s32 var_i;", "s32 var_i; s32 var_i2;"), ("return var_v0;", "return var_v0; var_i = 3;"), ("#define M2C", "#define M3C"),
       ("a += 0x10;", "a += 0x11;"), ("a + 4", "a + 0x14"), ("b + 6", "b - 6"), ("0x0)", "0x4)"), ("s32 *)a", "s16 *)a"), ("while (i < n)", "while (a != b)"),
       ("b = a + 8;", "b = a + 0x20;"), ("i = 0;", "i = 0; a = 0;"), ("var_far = var_cur + 0x20;", "var_far = var_cur + 0x20; var_far = 0;"), ("0x20", "0x0020"),
       ("0x40", "010"), ("s32 *, -4", "s32 *, 0x1C"), ("var_far += 0x30;", "var_far = var_far + 0x30;"), ("loop_1:\n", "loop_1:\n    var_i = var_i;\n")]


def args(rng):
    src = mutate(rng, rng.choice([SAVED, SAVED, SIMPLE]), MUT, rounds=(0, 0, 1, 1, 2))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    name = ("f" if "s16 *f" in src else "g") if rng.random() < .97 else "h"
    return [src, name]


FUNCTIONS = {"strided_record_cursor.variants": args, "strided_record_cursor.counted_goto_loop": args}
