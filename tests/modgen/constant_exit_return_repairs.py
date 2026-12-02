"""Generators for constant_exit_return_repairs (tests/module_diff.py): the three shapes m2c writes a constant exit in."""
from .common import mutate

CONST = '''s32 f(s32 arg0, s32 arg1) {
    s32 temp_s0;
    s32 temp_v0;
    s32 var_v0;

    temp_s0 = arg1 & 0xFF;
    if ((temp_s0 == 0xFF) || ((g(temp_s0) & 0xFF) == 0) || (temp_v0 = h(arg0 & 0x7F, temp_s0), var_v0 = temp_v0, (temp_v0 == -1))) {
        var_v0 = -1;
    }
    return var_v0;
}
'''
GUARD = '''s32 f(Obj *p) {
    s32 result;
    s32 other;

    other = 3;
    result = 0;
    if (p != NULL) {
        other = setup(p);
        result = 1;
        if (M2C_FIELD(p, u8 *, 0x10) != 0) {
            cleanup(p);
            result = 0;
        }
    }
    return result;
}
'''
FLOAT = '''f64 f(f64 x, u32 a, u32 b) {
    f64 result;
    s32 t;

    result = x;
    if ((a | b) == 0) {
        result = 0.0;
        if (x != 0.0) {
            if (x < 0.0) {
                t = (s32) x;
                result = 0.0;
            } else {
                result = x * 2.0;
            }
        }
    }
    return result;
}
'''
EDITS = {
    CONST: [("var_v0 = -1;", "var_v0 = 0x10U;"), ("var_v0 = -1;", "var_v0 = - 1;"), ("var_v0 = temp_v0, ", ""), ("var_v0 = temp_v0, ", "var_v0 = temp_v0, var_v0 += 1, "),
            ("    s32 var_v0;\n", ""), ("    s32 var_v0;\n", "    s32 *var_v0;\n"), ("    temp_s0 = arg1 & 0xFF;\n", "    var_v0 = 0;\n    temp_s0 = arg1 & 0xFF;\n"),
            ("    if ((", "    if (a) { b = 1; } else if (("), ("    if ((", "    while (x) if (("), ("temp_v0 == -1", "&var_v0 == 0"), ("return var_v0;", "return var_v0 + 1;"),
            ("temp_s0 = arg1", "temp_v0 = arg1"), ("    return var_v0;\n}\n", "    return var_v0;\n}\nvoid g(void) { x = 1; }\n")],
    GUARD: [("result = 1;", "result = 2;"), ("p != NULL", "p"), ("u8 *, 0x10", "u8 *, -0x10"), ("        other = setup(p);\n", "        if (x) { other = 1; }\n"),
            ("        other = setup(p);\n", "        other = setup(p;\n"), ("    s32 result;\n", ""), ("return result;", "return result + 0;"), ("cleanup(p);", "cleanup(q);"),
            ("    other = 3;\n", "    asm(\"x\");\n"), ("    other = 3;\n", "    { other = 3;\n"), ("    other = 3;\n", "    goto x;\n"), ("    other = 3;\n", ""),
            ("            result = 0;\n        }\n", "            result = 0;\n        }\n        other = 1;\n")],
    FLOAT: [("            } else {\n                result = x * 2.0;\n            }", "            } else {\n                lbl: result = x * 2.0;\n            }"),
            ("(a | b)", "(a & b)"), ("f64 result;", "double result;"), ("f64 result;", "s32 result;"), ("(s32) x", "(u32) x"), ("result = x;", "result = a;"),
            ("result = x * 2.0;", "result = x * 2.0 + result;"), ("    s32 t;\n", ""), ("    return result;\n}", "    return 0;\n}"), ("x != 0.0", "x != 1.0"),
            ("if (x < 0.0)", "if (x > 0.0)"), ("t = (s32) x;\n", "t = (s32) x; t = 1;\n"), ("volatile", "volatile"), ("    s32 t;\n", "    volatile s32 t;\n")],
}


def variants(rng):
    base = rng.choice([CONST] * 4 + [GUARD] * 3 + [FLOAT] * 3)
    src = mutate(rng, base, EDITS[base], rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .1:
        src = "int g;\n" + src
    return [src, "f" if rng.random() < .96 else "nothere"]


FUNCTIONS = {"constant_exit_return_repairs.variants": variants}
