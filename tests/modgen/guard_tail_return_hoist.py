"""Generators for guard_tail_return_hoist (tests/module_diff.py): the module's own test sources (the m2c draft with a join copy,
simple guards with different condition shapes, and the refusal cases) mutated so declarations, labels, reads and returns vary."""
from . import common

DRAFT = '''void *make(s32);
void *get();
s32 pick(s32, s32);

void *func_1(s32 arg0) {
    s32 temp_s0;
    void *var_s0;
    void *var_v0;

    var_v0 = get();
    if (var_v0 == NULL) {
        if (pick(0, 100) >= 51) {
            temp_s0 = pick(0, 65535);
            var_s0 = make(temp_s0);
        } else {
            var_s0 = make(arg0);
            M2C_FIELD(var_s0, s32 *, 0x18) = 0x4000;
        }
        M2C_FIELD(var_s0, s32 *, 0x78) = pick(0, 9);
        var_v0 = var_s0;
    }
    return var_v0;
}
'''
SIMPLE = '''int func_1(int a, void *p, s32 b) {
    if (%(cond)s) {
%(body)s    }
    return %(ret)s;
}
'''
CONDS = ["!p", "p == 0", "p != NULL", "a < b", "p == NULL && a", "a == 3", "(a)", "a >= b", "a > 1 || b", "!(a <= b)", "f(a) == 1", "a",
         "x->y == 0", "a ? b : 0"]
BODIES = ["        h();\n", "        p = g(p);\n", "        h();\n        k(a);\n", "        int t;\n        t = h();\n", "again:\n        a = h();\n",
          "", "        if (a) {\n            h();\n        }\n", "      h();\n  k();\n", "        return 3;\n", "\n        h();\n\n",
          "        a: b = 1;\n", "        x = y ? 1 : 2;\n", "        struct S s;\n"]
RETS = ["p", "a", "0", "-1", "0x10", "a + 1", "1 ;", "NULL"]
EDITS = [("    return var_v0;", "    pick(0, var_s0 != 0);\n    return var_v0;"), ("void *var_v0;", "long var_v0;"),
         ("var_s0 = make(arg0);", "var_s0 = make(&var_s0);"), ("M2C_FIELD(var_s0, s32 *, 0x78)", "M2C_FIELD(var_v0, s32 *, 0x78)"),
         ("var_v0 = var_s0;", "var_v0 = temp_s0;"), ("    var_v0 = get();", "    var_s0 = get();"), ("void *var_v0;\n", "void *var_v0;\n    void *var_v1;\n"),
         ("        if (pick(0, 100) >= 51) {", "        pick(0, var_s0);\n        if (pick(0, 100) >= 51) {"), ("    return var_v0;", "    return var_v0 + 1;"),
         ("    return var_v0;", "    h();\n    return var_v0;"), ("    }\n    return", "    } else {\n        k();\n    }\n    return"),
         ("void *var_s0;", "void *var_s0, *var_x;"), ("var_v0 == NULL", "!var_v0"), ("var_v0 == NULL", "var_v0 == NULL && arg0"),
         ("        var_v0 = var_s0;\n", "        var_v0 = var_s0; var_v0 = 1;\n"), ("void *var_v0;", "s32 var_v0;"),
         ("void *var_s0;\n", ""), ("temp_s0 = pick(0, 65535);", "temp_s0 = pick(0, 65535); var_v0 = 2;"), ("    var_v0 = get();\n", "    var_v0 = get();\n    k();\n"),
         ("    return var_v0;\n}", "    return var_v0;\n}\n}"), ("    }\n    return", "    } // end\n    return")]


def variants(rng):
    r = rng.random()
    if r < .45:
        src = DRAFT
        if rng.random() < .3:  # the already unified shape
            src = (src.replace("    var_v0 = get();", "    var_s0 = get();").replace("var_v0 == NULL", "var_s0 == NULL")
                   .replace("    return var_v0;", "    return var_s0;").replace("        var_v0 = var_s0;\n", "").replace("    void *var_v0;\n", ""))
    elif r < .93:
        src = SIMPLE % {"cond": rng.choice(CONDS), "body": rng.choice(BODIES), "ret": rng.choice(RETS)}
    else:
        src = common.c_text(rng, 12)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2))
    return [src, "func_1" if rng.random() < .97 else "other", ""]


FUNCTIONS = {"guard_tail_return_hoist.variants": variants}
