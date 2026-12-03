"""Generators for field_copy_reread (tests/module_diff.py): m2c locals that copy a field, with edits that break each safety check."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate

SOURCE = '''void f(void *p) {
    s32 a0;
    s32 a1;
    s32 v0;
    s32 masked;
    u16 v1;

    a0 = (*(s32 *)((s8 *)p + 0x34)); (*(s32 *)((s8 *)p + 0x34)) = a0 + (*(s32 *)((s8 *)p + 0x40));
    v0 = (*(s32 *)((s8 *)p + 0x34));
    a1 = (*(s32 *)((s8 *)p + 0x44));
    a0 = (*(s32 *)((s8 *)p + 0x38));
    do { v1 = (*(u16 *)((s8 *)p + 0x3A)) + (v0 >> 2); } while (0);
    do { (*(u16 *)((s8 *)p + 0x6A)) = v1; } while (0);
    masked = v1 & 0xFFFF;
    if (a0 < masked) {
        v0 = f3(p, a1);
        (*(s32 *)((s8 *)p + 0x3C)) = v0;
        return;
    }
    if (masked < a0) {
        (*(s32 *)((s8 *)p + 0x40)) = 1;
    }
}
'''

MEMBER = '''void f(T *p) {
    s32 a;
    s32 b;
    a = p->height;
    p->speed = 1;
    b = p->gravity;
    p->y = a + b;
    if (a < p->limit) { g(p, b); }
}
'''

SHORT = '''void f(u8 *p) {
    s32 a;
    a = (*(s32 *)((u8 *)p + 4));
    g();
    h(a);
}
'''

MACRO = '''void f(u8 *p) {
    s32 a;
    s32 b;
    a = M2C_FIELD(p, s32 *, 4);
    b = M2C_FIELD(p, s32 *, 0x10);
    M2C_FIELD(p, s32 *, 8) = a + b;
    if (b != 0) {
        M2C_FIELD(p, s32 *, 4) = 0;
        g(p, a);
    }
}
'''

COPY = SOURCE.replace('do { (*(u16 *)((s8 *)p + 0x6A)) = v1; } while (0);', 'do { copy = v1; (*(u16 *)((s8 *)p + 0x6A)) = copy; } while (0);').replace('    u16 v1;\n', '    u16 v1;\n    s32 copy;\n')

EDITS = [("0x34", "0x35"), ("0x34", "034"), ("0x3A", "0x6A"), ("0x6A", "0x6B"), ("u16 v1;", "s32 v1;"), ("s32 a0;", "u8 a0;"), ("0xFFFF", "255"), ("0xFFFF", "0xFF"), ("0xFFFF", "65535"),
         ("(s8 *)p + 0x6A", "(s8 *)p + 0x6B"), ("*(u16 *)((s8 *)p + 0x6A)", "*(s16 *)((s8 *)p + 0x6A)"), ("masked = v1 & 0xFFFF;", "masked = v1 & 0xFF0F;"),
         ("v0 = f3(p, a1);", "v0 = 3;"), ("f3(p, a1)", "(*f3)(p, a1)"), ("a1 = ", "a1 += "), ("a0 = a0", "a0 = a0"), ("do { v1", "{ v1"), ("a0++", "a0++"),
         ("(*(s32 *)((s8 *)p + 0x38));", "(*(s32 *)((s8 *)p + 0x38));\n    g();"), ("a1 = (*(s32 *)((s8 *)p + 0x44));", "a1 = (*(s32 *)((s8 *)p + 0x44));\n    p = q;"),
         ("(s8 *)p", "(u8 *)p"), ("(s8 *)p", "(char *)p"), ("(*(s32 *)", "(*(float *)"), ("if (a0 < masked)", "if (a0++ < masked)"), ("return;", "goto done;"),
         ("if (masked < a0) {", "if (masked < a0) {\n        a0 = 5;"), ("a0 < masked", "a0 == masked"), ("v0 >> 2", "--v0 >> 2"), ("= 1;", "= v0 = 1;")]
MEMBER_EDITS = [("p->speed = 1;", "p->height = 1;"), ("p->speed = 1;", "g(p);"), ("p->speed = 1;", "p->speed += 1;"), ("p->speed = 1;", "p = q;"), ("p->speed = 1;", "*q = 1;"),
                ("a = p->height;", "a = (p->height);"), ("s32 a;", "u8 a;"), ("b = p->gravity;", "b += p->gravity;"), ("g(p, b)", "g(p)"), ("g(p, b)", "g(p, b, a)"),
                ("a < p->limit", "a < b"), ("p->y = a + b;", "p->y = a + b; a = 4;"), ("s32 b;", "s32 b; s32 c;"), ("a + b", "a + a")]
SHORT_EDITS = [("g();", ""), ("g();", "x = 1;"), ("h(a);", "h(a, 1);"), ("(*(s32 *)((u8 *)p + 4));", "(*(s32 *)((u8 *)p + 4)); (*(s32 *)((u8 *)p + 4)) = 0;"),
               ("g();", "(*(s32 *)((u8 *)p + 8)) = 0;"), ("g();", "(*(s32 *)((u8 *)p + 6)) = 0;"), ("s32 a;", "s16 a;"), ("s32 a;", "u32 a;")]
MACRO_EDITS = [("M2C_FIELD(p, s32 *, 8) = a + b;", "M2C_FIELD(p, s32 *, 6) = a + b;"), ("M2C_FIELD(p, s32 *, 4) = 0;", "M2C_FIELD(p, s16 *, 4) = 0;"),
               ("M2C_FIELD(p, s32 *, 4) = 0;", "M2C_FIELD(p, s32 *, 0x10) = 0;"), ("g(p, a)", "g(p)"), ("g(p, a)", "g(p, a, b)"), ("a = M2C_FIELD(p, s32 *, 4);", "a = M2C_FIELD(p, s32 *, 04);"),
               ("s32 a;", "s8 a;"), ("b != 0", "b"), ("M2C_FIELD(p, s32 *, 0x10)", "M2C_FIELD(p, s64 *, 0x10)")]


def args(rng):
    k = rng.random()
    if k < .35:
        src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    elif k < .45:
        src = mutate(rng, COPY, EDITS, rounds=(0, 0, 1, 1, 2))
    elif k < .65:
        src = mutate(rng, MEMBER, MEMBER_EDITS, rounds=(0, 0, 1, 1, 2))
    elif k < .8:
        src = mutate(rng, SHORT, SHORT_EDITS, rounds=(0, 0, 1, 1))
    else:
        src = mutate(rng, MACRO, MACRO_EDITS, rounds=(0, 0, 1, 1, 2))
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"field_copy_reread.variants": args}
