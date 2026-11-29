"""Generators for call_load_temps_inline (tests/module_diff.py): byte reads staged before a call, mutated."""
from . import common

NAMES = ["copy", "func_8000C000", "f"]

SOURCE = """/* é */
s32 put(s32, s32, u8);

void copy(s32 dst, u8 *src, u32 size)
{
    u8 temp_v0;
    u8 temp_v1;
    s32 temp_a2;
    void *var_s3;

    var_s3 = src + 3;
    do {
        temp_a2 = (*(u8 *)((char *)(var_s3) + 0));
        temp_v0 = (*(u8 *)((char *)(var_s3) + -2));
        temp_v1 = (*(u8 *)((char *)(var_s3) + -1));
        { var_s3 += 4; }
        put(dst, (*src << 0x18) | (temp_v0 << 0x10) | (temp_v1 << 8) | temp_a2, temp_a2);
        dst += 4;
        src += 4;
        size -= 4;
    } while (size >= 4U);
}
"""

SECOND = """
void copy(u8 *p, s32 n)
{
    s16 a;
    s32 b;
    u8 *q;
    s16 *w;

    a = *w;
    b = *(u8 *) (q + 1);
    do { q += 2; } while (0);
    store(n, a + b);
    a = p[3];
    b = w[-1];
    q -= 0x10;
    store(a, b);
}
"""

EDITS = [
    ("size -= 4;", "size -= temp_v0;"), ("    u8 temp_v1;", "    s8 temp_v1;"), ("    u8 temp_v1;", "    u16 temp_v1;"), ("temp_a2, temp_a2", "temp_a2"),
    ("put(dst, (", "put((s32) var_s3, ("), ("put(dst, (", "put(next(dst), ("), ("put(dst, (", "x = put(dst, ("), ("put(dst, (", "put(dst, ("),
    ("var_s3 = src + 3;", "var_s3 = src + 3;\n    keep(&var_s3);"), ("var_s3 = src + 3;", "var_s3 = src + 3;\n    var_s3 = &var_s3;"),
    ("{ var_s3 += 4; }", "var_s3 += 4;"), ("{ var_s3 += 4; }", "do { var_s3 += 4; } while (0);"), ("{ var_s3 += 4; }", "var_s3 -= 4;"),
    ("{ var_s3 += 4; }", ""), ("(char *)(var_s3) + 0", "(char *)(var_s3) + 0x10"), ("(*(u8 *)((char *)(var_s3) + -2))", "*var_s3"),
    ("(*(u8 *)((char *)(var_s3) + -2))", "var_s3[2]"), ("(*(u8 *)((char *)(var_s3) + -2))", "(*(s8 *)((char *)(var_s3) + -2))"),
    ("temp_v0 = (*(u8", "temp_v0 = volatile (*(u8"), ("temp_v0 = (*(u8", "temp_v0 = foo(*(u8"), ("temp_v0 = (*(u8", "temp_v0++ + (*(u8"),
    ("    void *var_s3;\n", ""), ("    void *var_s3;\n", "    u8 *var_s3;\n"), ("s32 put(s32, s32, u8);", "s32 put(s32, s32, u8, ...);"),
    ("s32 put(s32, s32, u8);", "s32 put(s32, s32, u8);\ns32 put2(s32, u8);"), ("s32 put(s32, s32, u8);", "s32 put(s32);"),
    ("while (size >= 4U);", "while (size >= 4U);\n    asm(\"x\");"), ("dst += 4;", "#define X 1\n    dst += 4;"), ("do {", "do {\n        use(temp_a2);"),
    ("temp_a2 = (", "temp_a2 += ("), ("temp_a2 = (", "temp_a2 = x + ("), ("    s32 temp_a2;", "    u8 temp_a2;"), ("    s32 temp_a2;\n", "    s32 temp_a2, other;\n"),
    ("    u8 temp_v0;\n", ""), ("void copy(s32 dst, u8 *src, u32 size)", "void copy(s32 dst, u8 *src, u32 size, void *var_s3)"),
    ("temp_a2 = (", "temp_a2 = *(u8 *)("), ("temp_a2 = (", "temp_a2 = (u8 *)("), ("u8 temp_v0;", "u8 temp_v0 = 0;"),
    ("s16 a;", "u16 a;"), ("s16 a;", "u8 a;"), ("s32 b;", "u8 b;"), ("a = *w;", "a = *(s16 *) w;"), ("a = *w;", "a = (*w);"), ("q += 2", "q += 2 + a"),
    ("store(n, a + b)", "store(n, a + b, q)"), ("store(n, a + b)", "store(n, a + b, a)"), ("q -= 0x10;", "q -= 0x10; keep(&q);"), ("a = p[3];", "a = p[-3];"),
    ("a = p[3];", "a = p[i];"), ("b = w[-1];", "b = *(s16 *)(w + 1);"), ("s16 *w;", "s16 *w;\n    u8 *p;"), ("store(a, b);", "store(a, b, b);"),
]


def args(rng):
    name = rng.choice(NAMES)
    r = rng.random()
    if r < 0.03:
        return [common.c_text(rng, 20), name, ""]
    base = rng.choice([SOURCE] * 5 + [SECOND, SOURCE + SECOND.replace("copy", "other")])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2, 3))
    fn = name if rng.random() < 0.95 else "other"
    return [src.replace("copy", fn), name, ""]


FUNCTIONS = {"call_load_temps_inline.variants": args}
