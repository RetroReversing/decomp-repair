"""Generators for local_inline_repairs (tests/module_diff.py): m2c temporaries read at several uses, adjacent assignment/store pairs, constant locals, and the measured record-copy swap."""
from .common import mutate

SOURCES = [
    '''extern u8 T[];

void f(s32 a) {
    s32 off = (a & 0xFFFF) * 100;

    if (*(f32 *)(T + off) < 1.0f) {
        *(f32 *)(T + off) = 0.0f;
    } else {
        T[off] = 2;
    }
}
''',
    ('extern u8 D_8011F2F2[];\nvoid f(s32 a) {\n    u16 *t;\n\n'
     '    t = (u16 *)((u8 *)&D_8011F2F2 + ((a & 0xFFFF) * 0x64));\n    *t = *t & 0xFFEF;\n}\n'),
    ('void f(u8 *p) {\n    f32 t;\n    t = g(*(u16 *)(p + 0x40)) * 2.0f + 1.0f;\n'
     '    *(u8 *)(p + 0xC) = (u32)t;\n}\n'),
    ('extern u8 T[];\nvoid f(void) {\n    int i;\n    char c2;\n    register unsigned short c1;\n'
     '    g(); c2 = 2; c1 = 1;\n    i = 0;\n    do {\n        T[i] = c2;\n        T[i + 1] = c1;\n'
     '        i++;\n    } while (i < 4);\n}\n'),
    '''void g(s32, s32);
extern char T[];

s32 f(s32 a, s32 b) {
    s32 h = g0();
    if (h != -1) {
        u32 high = (u32)(b & 0xffff) >> 7;
        do {
            if (T[h] & 2) {
                g(h, high);
            } else {
                g(h + 1, high);
            }
            h = T[h];
        } while (h != -1);
    }
    return h;
}
''',
    '''extern u8 T[];

void f(void) {
    void *row;

    row = T + 0xC0;
    g(row, 1);
    g(row, 2);
}
''',
    '''extern u8 T[];

void f(void) {
    void *row;

    g(&D_80100000);
    row = (s8 *)&D_80100000 + 0xC0;
    g(row);
    g(row);
    g(&D_80100000);
}
''',
    '''void f(s32 a, s32 b) {
    s32 x;
    s32 y;
    x = a + b; y = x * 2;
    out[0] = y;
    q = x;
    z = g(a);
    out[1] = z;
    w = a << 2;
    arr[w] = 1;
}
''',
]
EDITS = [("a = 1;", ""), ("T[off] = 2;", "T[off] = 2; a = 1;"), ("T[off] = 2;", "T[off] = 2; off = 3;"), ("(a & 0xFFFF) * 100", "g(a)"), ("(a & 0xFFFF) * 100", "a++"), ("(a & 0xFFFF)", "(&a)"),
         ("h = T[h];", "h = T[h]; b = h;"), ("T[i] = c2;", "T[i] = c2; c2 = 0;"), ("c2 = 2;", "c2 = g();"), ("(u32)t;", "h(t);"), ("&D_8011F2F2", "&a"), ("    }\n}", "    }\n    use(off);\n}"),
         ("int i;", "int i;\n    s32 off;"), ("g(row, 2);", "g(row, 2);\n    row = 0;"), ("g(row);\n", "g(row);\n    h(&row);\n"), ("f32 t;", "f32 t;\n    f32 u;"),
         ("q = x;", "q = x + 1;"), ("out[1] = z;", "out[1] = z; z = 0;"), ("arr[w] = 1;", "arr[w] = w;"), ("w = a << 2;", "w = a << 2;\n    k = w;"), ("x = a + b; y", "x = a + b;\n    y"),
         ("u32 high", "u32 other = 1;\n        u32 high"), ("void *row;", "void *row, *row2;"), ("row = T + 0xC0;", "row = T + 0xC0, 0;"), ("g(row, 1);", "g(row, row);"),
         ("T[i + 1] = c1;", "T[i + 1] = c1 + c2;"), ("g(h + 1, high);", "g(h + 1, high + 1);")]

RECORD = """typedef struct { f32 x, y, z; } Vector;
void f(void *base, unsigned index) {
    void *address;
    f32 dest[3];
    address = base + index * 12;
    *((Vector *) dest) = *((Vector *) address);
    sink(dest);
}"""
ROWS = [['r', 'lw $v1, ($v0)', 'lw $v0, ($v1)'], ['r', 'lw $a1, 4($v0)', 'lw $a1, 4($v1)'], ['r', 'lw $a2, 8($v0)', 'lw $a2, 8($v1)'], ['r', 'sw $v1, 0xb0($sp)', 'sw $v0, 0xb0($sp)']]
RECORD_EDITS = [("sink(dest);", "sink(address);"), ("    address =", "    if (index)\n        address ="), ("    address =", "    f32 *dest = other();\n    address ="), ("base + index * 12", "base + index"),
                ("void *address;", "int address;"), ("f32 dest[3];", "f32 dest[4];"), ("Vector *) dest", "Vector *) other"), ("sink(dest);", "sink(dest); sink(dest);")]
HEADERS = ["", "", "", "", "#define f32 float", "#define address a", "#define Vector V", "#undef x"]


def args(rng):
    src = mutate(rng, rng.choice(SOURCES), EDITS, rounds=(0, 0, 1, 1, 2))
    out = [src, "f" if rng.random() < .96 else "g"]
    if rng.random() < .15:
        out.append(rng.choice([0, 1, 2, 3, 8]))
    return out


def record_args(rng):
    src = mutate(rng, RECORD, RECORD_EDITS, rounds=(0, 0, 0, 1, 2))
    rows = [list(r) for r in ROWS]
    k = rng.random()
    if k < .1:
        rows = rows[:-1]
    elif k < .3:
        i, j = rng.randrange(4), rng.choice([1, 2])
        rows[i][j] = rng.choice(["nop", rows[i][j].replace("$v0", "$v2"), rows[i][j].replace("4(", "8("), rows[i][j].replace("($v1)", "($v2)"), rows[i][j].replace("4($", "04($")])
    elif k < .35:
        rows[0][1] = "lw $v1, 0x0($v0)"
    return [src, "f" if rng.random() < .96 else "g", rows, rng.choice(HEADERS)]


FUNCTIONS = {"local_inline_repairs.variants": args, "local_inline_repairs.measured_record_copy_inline": record_args}
