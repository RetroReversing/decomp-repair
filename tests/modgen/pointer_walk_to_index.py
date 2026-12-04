"""Generators for pointer_walk_to_index (tests/module_diff.py): the test file's m2c walk (a byte-stepped pointer beside a counter), its
typed-record variant and the indexed loop for the reverse direction, mutated in the places the module checks."""
from .common import mutate, test_constants

C = test_constants("pointer_walk_to_index")
WALK, REVERSE = C["WALK"], C["REVERSE"]
TYPED = """typedef struct Rec { s32 a; s32 b; } Rec;
extern Rec *tab;
void func_80021060(s32 n) {
    s32 i;
    Rec *p;

    i = 0;
    p = tab;
    while (i < n) {
        p->a = p->b;
        *p = *p;
        i++;
        p++;
    }
}
"""
WALK_EDITS = [("return var_a1;", "return var_v1;"), ("var_a2 = 0;", "var_a2 = 1;"), ("var_a1 += 1;", "var_a1 += 1;\n                continue;"), ("var_v1 += 0x13C;", "var_v1 += var_a1;"),
              ("var_v1 += 0x13C;", "var_v1 = var_v1 + 0x13C;"), ("var_v1 += 0x13C;", "var_v1 += 0x13Cu;"), ("var_v1 += 0x13C;", "var_v1 += 4;"), ("var_a2 += 1;", "var_a2++;"), ("var_a2 += 1;", "var_a2 = var_a2 + 1;"),
              ("void *var_v1;", "Rec *var_v1;"), ("void *var_v1;", "s32 *var_v1;"), ("void *var_v1;", "u8 *var_v1;"), ("M2C_FIELD", "F"), ("M2C_FIELD(var_v1, f32 *, 0) =", "func(var_v1), M2C_FIELD(var_v1, f32 *, 0) ="),
              ("do {", "do {\nlab:"), ("} while (var_a2 < count);", "} while (var_a2 < count);\n    var_v1 = 0;"), ("var_v1 = table;", "var_v1 = table;\n        var_a2 = 0;"), ("0x13C", "0x010"),
              ("if (count > 0) {", "if (count > 0) {\n        var_a1 = var_a2;"), ("void *var_v1;", "M2C_UNK *var_v1;"), ("extern void *table;", "extern void *table;\ntypedef s32 M2C_UNK;"),
              ("f32 *, 0)", "f32 *, 0x0)"), ("M2C_FIELD(var_v1, s32 *, 0x14)", "M2C_FIELD(var_v1, s32 *, -0x14)"), ("M2C_FIELD(var_v1, f32 *, 0) =", "M2C_FIELD(var_v1, f32 *, 0) = 0;\n M2C_FIELD(var_v1, f32 *, 0) ="),
              ("var_a1 += 1;", "var_a1 += 1;\n                var_a2 += 2;")]
MACRO = "#define F(p, T, o) (*(T)((s8 *)(p) + (o)))"
REV_EDITS = [("i = 0;", "i = 2;"), ("i = 0;", "i = n0;"), ("i++", "++i"), ("i++", "i += 1"), ("D_8017B20C[i].b = id;", "D_8017B20C[i] = D_8017B20C[i];"), ("n++;", "n++;\n            i = 0;"), ("n++;", "n++;\n            func(i);"),
             ("D_8017B20C[i].b = id;", "other[i].b = id;"), ("extern Rec *D_8017B20C;", "extern Rec D_8017B20C[];"), ("extern Rec *D_8017B20C;", "extern s32 *D_8017B20C;"), ("extern Rec *D_8017B20C;", "extern void *D_8017B20C;"),
             ("D_8017B20C[i].a == id", "D_8017B20C[i].a == i"), ("n++;", "n++;\n            D_8017B20C++;"), ("n++;", "n++;\n            g(&D_8017B20C[i]);"), ("for (", "while (0);\n    for (")]


def args(rng):
    k = rng.random()
    if k < .45:
        src = mutate(rng, WALK, WALK_EDITS, rounds=(0, 0, 0, 1, 1, 2))
        if rng.random() < .15:
            src = src.replace("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))", MACRO).replace("M2C_FIELD", "F")
        name = "func_80021060"
    elif k < .65:
        src = mutate(rng, TYPED, [("i++;", "i += 1;"), ("p++;", "p += 1;"), ("p++;", "p += 2;"), ("*p = *p;", "f(p);"), ("Rec *p;", "s32 *p;"), ("p->a = p->b;", "p = tab;"), ("i = 0;", "i = 1;"), ("while (i < n) {", "while (i < n) {\n        continue;")], rounds=(0, 0, 1, 1))
        name = "func_80021060"
    else:
        src = mutate(rng, REVERSE, REV_EDITS, rounds=(0, 0, 0, 1, 1, 2))
        name = "func_8008D804"
    return [src, name if rng.random() < .96 else "nope", rng.choice(["", "", MACRO, "typedef s32 M2C_UNK;"])]


FUNCTIONS = {"pointer_walk_to_index.variants": args}
