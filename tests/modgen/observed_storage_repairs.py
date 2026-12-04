"""Generators for observed_storage_repairs (tests/module_diff.py): a record store/reload beside its header, and adjacent stack arrays."""
from . import common

HEADER = 'typedef struct { float a; int flag; float b; } Vec;'
RELOAD = 'void f(Vec *p) { p->a = 1.0f; p->flag = 0; p->b = p->a; }'
HEADERS = [HEADER, 'typedef struct { double a; int flag; double b; } Vec;', 'struct Vec { f32 a; s32 flag; f32 b; };\nstruct Vec2 { float a; };',
           'typedef struct Vec { f64 a; int flag; int b; } Vec;', 'typedef struct { int a; float b; } Vec;', HEADER + '\n' + HEADER, '']
RELOAD_EDITS = [("p->flag = 0;", "g(p);"), ("p->flag = 0;", "p->flag = 0; p->b = 2;"), ("p->flag = 0;", "p->flag = q;"), ("p->flag = 0;", "p->flag == 0;"),
                ("Vec *p", "struct Vec *p"), ("Vec *p", "Vec *p, Vec *q"), ("p->b = p->a;", "p->b = p->flag;"), ("p->b = p->a;", "p->b = p->a ;"),
                ("1.0f", "x"), ("{ p->a", "{ int z; p->a"), ("p->flag = 0;", "p->flag = 0; p->flag = 1; p->b = 5;"), ("void f", "int f"),
                ("p->a = 1.0f;", "p->a = 1.0f; p->flag = 2;"), ("Vec", "Vec2")]


def reload_args(rng):
    src = RELOAD
    for _ in range(rng.choice([0, 0, 1, 1, 2])):
        old, new = rng.choice(RELOAD_EDITS)
        src = src.replace(old, new, 1)
    if rng.random() < .1:
        src = src.replace("{ p", "{\n    volatile int v;\n    p", 1)
    if rng.random() < .05:
        src = src.replace("p->flag = 0;", "p->flag = 0;\n#define X 1", 1)
    return [src, rng.choice(["f"] * 15 + ["g"]), rng.choice(HEADERS[:1] * 5 + HEADERS), rng.choice([4, 4, 4, 8, 8, 2, 0])]


STACK = 'void f(void) { float dead[4]; float buf[2]; fill(buf); }'
STACK_EDITS = [("float dead[4]", "int dead[4]"), ("fill(buf);", "fill(dead); fill(buf);"), ("fill(buf);", "t = sizeof(buf); fill(buf);"), ("fill(buf);", "fill(&buf);"),
               ("fill(buf);", "fill(&buf[1]);"), ("float buf[2]", "float buf[0x2]"), ("float dead[4]", "float dead[1]"), ("float buf[2];", "float buf[2]; float c[5];"),
               ("float dead[4]", "double dead[4]"), ("float buf[2]", "double buf[2]"), ("float buf", "u8 buf"), ("float dead", "u8 dead"), ("float dead[4];", "float dead[4]; x = 1;"),
               ("fill(buf);", "goto l;"), ("float", "s16"), ("float", "u32"), ("[2]", "[08]"), ("void f", "int f"), ("fill(buf);", "dead[0] = 1;")]


def stack_args(rng):
    src = STACK
    for _ in range(rng.choice([0, 0, 1, 1, 2, 3])):
        old, new = rng.choice(STACK_EDITS)
        src = src.replace(old, new, 1)
    disp = [rng.choice([4, 4, -4, 8, 16, 0, 3, 2, 1, -2, 12, 6, 24]) for _ in range(rng.choice([0, 1, 1, 2, 3]))]
    return [src, rng.choice(["f"] * 12 + ["g"]), rng.choice(["", "", "", "#define X 1"]), disp]


FUNCTIONS = {"observed_storage_repairs.staged_reload": reload_args, "observed_storage_repairs.redistribute": stack_args}
