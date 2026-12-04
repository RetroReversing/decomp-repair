"""Generators for byte_pointer_record_view (tests/module_diff.py): the object state handler of tests/test_byte_pointer_record_view.py
and a libaudio-style voice allocator with mutations (clashing casts, overlaps, pointers taken by address, literal locals read twice)."""
from .common import mutate, test_constants

_C = test_constants("byte_pointer_record_view")
SOURCE, CALLEES = _C["SOURCE"], _C["CALLEES"]
SOURCE2 = """extern u8 *D_80100000;
s32 alloc(u8 *temp, s32 count) {
    s32 sp10;
    s32 i;
    u8 *q;
    char *name;

    q = temp;
    sp10 = *(s32 *) (temp + 0x8);
    *(s16 *) (q + 0x4) = (s16) count;
    *(volatile u8 *) (D_80100000 + 0x1) = 1;
    i = 0x100;
    name = (char *) (temp + 0x20);
    *(f32 *) (temp + 0x10) = *(f32 *) (q + 0x14) + (f32) i;
    use(&sp10, i);
    return *(s32 *) (q + 0xC) + sp10;
}
"""
EDITS = [
    ("func_8004303C(*(void **) (obj + 0xA8));", "func_8004303C(obj + 4);"), ("    return 0;\n}\n", "    return obj[3];\n}\n"), ("func_8004303C(*(void **) (obj + 0xA8));", "func_8004303C(&obj);"),
    ("t = *(s32 *) (D_800B3960 + 0x10);", "t = *(u16 *) (D_800B3960 + 0x10);"), ("k = *(s32 *) (D_800B3964 + 0x7C);", "k = *(s32 *) (D_800B3964 + 0x7E);"), ("    return 0;\n}\n", "    return k;\n}\n"),
    ("k = 0x8000;", "k = -0x8000;"), ("k = 0x8000;", "k = 32768;"), ("k = 0x8000;", "k = 0x8000;\n    k = 2;"), ("k = 0x8000;", "if (t) { k = 0x8000; }"), ("(obj + 0x88)", "(obj + 088)"),
    ("(obj + 0x88)", "(obj + 0x89)"), ("*(s32 *) (obj + 0x88) = 1;", "*(s16 *) (obj + 0x88) = 1;"), ("s32 t;", "s32 t;\n    s32 Rec_handler_obj;"), ("u8 *p;", "u8 *p;\n    u8 *r;\n    r = p;"),
    ("p = D_800B3960;", "p = D_800B3960 + 4;"), ("p = D_800B3960;", "p = D_800B3964;"), ("*(volatile f32 *) (p + 0xC)", "*(f32 *) (p + 0xC)"), ("handler(u8 *obj)", "handler(char *obj, void *x)"),
    ("handler(u8 *obj)", "handler(u8 *obj, u8 *o2)"), ("extern u8 *D_800B3964;", "extern s32 *D_800B3964;"), ("t = *(s32 *)", "t = sizeof(t) + *(s32 *)"), ("*(void **) (obj + 0xD8)", "*(s32 *) (obj + 0xD8)"),
    ("*(void **) (obj + 0xD8) = func_8007E1AC;", "*(void **) (obj + 0xD8) = func_8007E1AC; obj++;"), ("(obj + 0x10)", "(obj + 0x11)"), ("f = *(f32 *) (obj + 0xC)", "f = *(const f32 *) (obj + 0xC)"),
    ("*(u8 * volatile *) (p + 0xA8)", "*(u8 * *) (p + 0xA8)"), ("s32 handler", "static s32 handler"), ("s32 handler(", "s32 handler2(void);\ns32 handler("),
]
EDITS2 = [
    ("use(&sp10, i);", "use(sp10, i);"), ("i = 0x100;", "i = 0x100;\n    i = 0x200;"), ("*(s16 *) (q + 0x4)", "*(s32 *) (q + 0x4)"), ("(temp + 0x8)", "(temp + 0x6)"), ("q = temp;", "q = D_80100000;"),
    ("char *name;", "char *name;\n    s32 z;"), ("(f32) i", "(f32) 0x100"), ("(char *) (temp + 0x20)", "(temp + 0x20)"), ("return", "q++; return"), ("i = 0x100;", "i = 256u;"), ("temp", "buf"), ("alloc(", "alloc2("),
    ("*(f32 *) (q + 0x14)", "*(f32 *) (q + 0x12)"), ("*(volatile u8 *) (D_80100000 + 0x1)", "*(volatile u16 *) (D_80100000 + 0x1)"), ("u8 *q;", "u8 *q, *w;"),
]
CALLEE_EDITS = [("Obj *func_80023874(s32 arg0, Obj *arg1)", "Obj *func_80023874(s32 arg0)"), ("Obj *func_80023874(s32 arg0, Obj *arg1)", "Obj *func_80023874(s32 a, s32 b, s32 c)"), ("func_80023874", "other")]


def args(rng):
    if rng.random() < .75:
        src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
        name = "handler"
    else:
        src = mutate(rng, SOURCE2, EDITS2, rounds=(0, 1, 1, 2))
        name = "alloc"
    callees = "" if rng.random() < .5 else mutate(rng, CALLEES, CALLEE_EDITS, rounds=(0, 0, 1))
    return [src, name if rng.random() < .96 else "nope", callees]


FUNCTIONS = {"byte_pointer_record_view.variants": args}
