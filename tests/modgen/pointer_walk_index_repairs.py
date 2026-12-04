"""Generators for pointer_walk_index_repairs (tests/module_diff.py): m2c pointer walks, guarded runtime-bound walks and byte cursors."""
from . import common

NAMES = ["f", "func_8000C000", "walk"]

DRAFT = '''/* é */
extern void *D_A[];
void g(void *);

void f(void) {
    unsigned long var_s2;
    void **var_s0;
    void *temp_a0;

    var_s2 = 0;
    var_s0 = D_A;
    do {
        temp_a0 = *var_s0;
        if (temp_a0 != NULL) {
            g(*var_s0);
        }
        var_s2 += 1;
        var_s0 += 1;
    } while (var_s2 < 4U);
}
'''

GUARDED = '''extern u32 limit;
extern void *items;
void consume(void *);

void f(void) {
    u8 __repair_frame[8];
    u32 i;
    void **cursor;

    i = 0;
    if (limit != 0) {
        cursor = &items;
        do {
            consume(*cursor);
            i++;
            cursor++;
        } while (i < (u32) limit);
    }
}
'''

BYTES = '''extern s32 D_800C4470;
extern s32 D_800C4474;
void f(void) {
    u32 var_s2;
    char *var_s0;
    char *var_s1;

    var_s2 = 0;
    var_s1 = &D_800C4474;
    var_s0 = &D_800C4470;
    do {
        use(*(s32 *)var_s0, *(s32 *)var_s1);
        var_s1 += 4;
        var_s2 += 1;
        var_s0 += 4;
    } while (var_s2 == 0);
}
'''

EDITS = [
    ("void **var_s0;", "s32 *var_s0;"), ("g(*var_s0);", "g(var_s0);"), ("g(*var_s0);", "*var_s0 = 0;"), ("g(*var_s0);", "var_s0[1] = 0;"),
    ("g(*var_s0);", "break;"), ("g(*var_s0);", "g(*var_s0++);"), ("g(*var_s0);", "g(&*var_s0);"), ("var_s2 < 4U", "var_s2 < n"), ("var_s2 < 4U", "var_s2 < 0"),
    ("var_s2 < 4U", "var_s2 < (u32) 4"), ("var_s2 < 4U", "var_s2 < 0x10"), ("var_s2 < 4U", "var_s2 < 0x0"), ("var_s2 < 4U", "var_s2 < (4)"),
    ("var_s2 += 1;", "var_s2++;"), ("var_s2 += 1;", "++var_s2;"), ("var_s2 += 1;", "var_s2 = var_s2 + 1;"), ("var_s0 += 1;", "var_s0++;"),
    ("var_s0 += 1;", "var_s0 = var_s0 + 1;"), ("var_s0 += 1;", "var_s0 += 2;"), ("var_s2 = 0;", "var_s2 = 1;"), ("var_s2 = 0;", ""),
    ("var_s0 = D_A;", "var_s0 = &D_A[0];"), ("var_s0 = D_A;", "var_s0 = &D_A;"), ("var_s0 = D_A;", "var_s0 = D_B;"),
    ("extern void *D_A[];", "extern void *D_A;"), ("extern void *D_A[];", "extern const void *D_A[];"), ("extern void *D_A[];", "static void *D_A[4];"),
    ("    } while (var_s2 < 4U);\n", "    } while (var_s2 < 4U);\n    g(var_s0);\n"), ("    } while (var_s2 < 4U);\n", "    } while (var_s2 < 4U);\n    g(D_A);\n"),
    ("var_s2 += 1;\n        var_s0 += 1;", "var_s0 += 1;\n        var_s2 += 1;"), ("temp_a0 = *var_s0;", "var_s2 = 3; temp_a0 = *var_s0;"),
    ("temp_a0 = *var_s0;", "goto done; temp_a0 = *var_s0;"), ("unsigned long var_s2;", "u32 var_s2;"), ("g(*var_s0);", "g(a & *var_s0);"),
    ("g(*var_s0);", "g(a * *var_s0);"), ("g(*var_s0);", "g(2 *var_s0);"), ("    var_s2 = 0;\n", "    var_s2 = 0;\n    "),
    ("limit != 0", "another != 0"), ("extern u32 limit;", "extern s32 limit;"), ("extern u32 limit;", "extern volatile u32 limit;"),
    ("    }\n}", "    } else {\n        consume(0);\n    }\n}"), ("cursor = &items;", "consume(0);\n        cursor = &items;"),
    ("limit);\n    }", "limit);\n        consume(0);\n    }"), ("i = 0;", "consume(__repair_frame);\n    i = 0;"), ("    u8 __repair_frame[8];\n", ""),
    ("(u32) limit", "limit"), ("(u32) limit", "(unsigned int) limit"), ("limit != 0", "limit != 0U"), ("u32 i;", "unsigned i;"), ("u32 i;", "s32 i;"),
    ("u8 __repair_frame[8];", "u8 __repair_frame[8]; u8 __repair_frame2[2];"), ("i++;\n            cursor++;", "cursor++;\n            i++;"),
    ("== 0", "== 1"), ("== 0", "== 0U"), ("var_s1 += 4;", "var_s1 += 8;"), ("var_s1 += 4;", ""), ("extern s32 D_800C4470;", "extern u8 D_800C4470;"),
    ("extern s32 D_800C4470;", "static const s32 D_800C4470;"), ("use(*(s32 *)var_s0", "use(*(s16 *)var_s0"), ("use(*(s32 *)var_s0", "use(var_s0"),
    ("use(*(s32 *)var_s0", "use(*(s32 *)var_s0 + 1, *(s32 *)var_s0"), ("var_s2 = 0;", "var_s2 = 0;\n    var_s3 = 0;"), ("    var_s1 = &D_800C4474;\n", ""),
    ("    } while (var_s2 == 0);", "    } while (var_s2 == 0);\n    use(var_s1);"), ("    } while (var_s2 == 0);", "    } while (var_s2 == 0);\n    use(var_s2);"),
    ("char *var_s0;", "void *var_s0;"), ("{\n    u32 var_s2;", "{\n    u32 var_s2;\n    u8 __repair_frame[4];"),
]


def args(rng):
    name = rng.choice(NAMES)
    r = rng.random()
    if r < 0.03:
        return [common.c_text(rng, 20), name]
    base = rng.choice([DRAFT] * 3 + [GUARDED] * 3 + [BYTES] * 3 + [DRAFT + BYTES.replace("void f", "void other")])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < 0.2:
        src = src.replace("    do {", "    do {").replace("\n    ", "\n        ", 3)
    fn = name if rng.random() < 0.95 else "other"
    return [src.replace("void f(", f"void {fn}("), name]


FUNCTIONS = {
    "pointer_walk_index_repairs.variants": args,
    "pointer_walk_index_repairs.frame_variants": args,
    "pointer_walk_index_repairs.without_unused_padding": args,
}
