"""Generators for guard_shape_repairs (tests/module_diff.py): the early-return, entry-loop and single-exit sources of its tests, mutated."""
import random
from modgen.common import mutate

EARLY = '''void f(void *a, f32 b) {
    void *t;

    t = *(void **)((s8 *)a + 0x18);
    if (t == NULL) {
        *(s32 *)((s8 *)a + 0x24) = 0x1E8;
        return;
    }
    *(s32 *)((s8 *)a + 0x24) = (s32)(b * *(f32 *)((s8 *)t + 8));
}
'''
LOOP = '''void *f(void *a, s32 k) {
    void *p;

    p = *(void **)((u8 *)a + 0x64);
    if (p == NULL) {
        return NULL;
    }
    do {
        if (*((u8 *)p + 0x32) == k) {
            return p;
        }
        p = *(void **)p;
    } while (p != NULL);
    return NULL;
}
'''
GUARDED = '''s32 f(void *arg0) {
    if (arg0 != NULL) {
        return func_80018364(*(s32 *)((s8 *)arg0 + 0x18), *(u16 *)((s8 *)arg0 + 0x1C), func_80018030(*(u16 *)((s8 *)arg0 + 0x1E)) & 0xFFFF);
    }
    return 0;
}
'''
SINGLE = '''u8 *f(u8 *p, s32 n) {
    s32 i;

    if (p == NULL) {
        n = 0;
        return NULL;
    }
    i = n + 1;
    p[i] = 2;
    return p + i;
}
'''
EDITS = [
    ("return NULL;\n    }\n    do", "return a;\n    }\n    do"), ("while (p != NULL)", "while (k != 0)"), ("0x1E8;", "0x1E8; if (b) return;"),
    ("(s32)(b", "goto x; x: (s32)(b"), ("return;", "return 1;"), ("    *(s32 *)((s8 *)a + 0x24) = (s32)", "    else *(s32 *)((s8 *)a + 0x24) = (s32)"),
    ("(s32)(b", "b ? 1 : (s32)(b"), ("s32 f", "void f"), ("    return 0;\n", "    if (arg0) return 1;\n    return 0;\n"), ("    return 0;\n", "    goto x;\nx:\n    return 0;\n"),
    ("    }\n    return 0;", "    } else {\n        return 0;\n    }"), ("arg0", "ret"), ("t == NULL", "t"), ("t == NULL", "!t"), ("p == NULL", "n < 3"),
    ("p != NULL", "p"), ("t == NULL", "t == NULL && b"), ("void *t;\n", "void *t;\n#define Q 1\n"), ("static ", ""), ("u8 *f", "static inline u8 *f"),
    ("u8 *f", "extern u8 f"), ("void f", "/* c */ void f"), ("p[i] = 2;", "p[i] = 2; return;"), ("while (p != NULL);", "while (p != NULL) ;"),
    ("return NULL;\n    }\n    do", "return NULL;\n    }\n    else do"), ("void *f(", "void *(*f)("), ("s32 f(void *arg0)", "const s32 *f(void *arg0)"),
]


def args(rng):
    src = rng.choice([EARLY, LOOP, GUARDED, SINGLE, EARLY, GUARDED, SINGLE])
    src = mutate(rng, src, EDITS, rounds=(0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .96 else "g"]


def cond(rng):
    return [rng.choice(["x", "!x", " ! x ", "a == b", "a != 0", "a < b", "!(a <= b)", "a && b", "p->x >= 3", "f(a, b) == 0", "(a)", "", "a = b", "a ? b : c", "a->b", "a << 1", "!x == y", "1"])]


FUNCTIONS = {"guard_shape_repairs.variants": args, "guard_shape_repairs.opposite": cond}
