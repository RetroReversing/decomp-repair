"""Generators for rebase_loop_helper (tests/module_diff.py): m2c's offset-to-pointer loops of a loader, with edits that break each guard."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate

LOOP = '''        {i} = 0;
        if ({i} < count) {{
            do {{ cursor{n} = M2C_FIELD(arg0, void ***, {at}); }} while (0);
            do {{
                value{n} = *cursor{n};
                do {{ {i} += 1; }} while (0);
                if (value{n} != NULL) {{
                    *cursor{n} = (s32)value{n} + (s32)arg0;
                }}
                cursor{n} += 1;
            }} while ({i} < count);
        }}
'''

SOURCE = '''s32 load_bank(void *arg0) {
    s32 count;
    s32 var_a0;
    s32 var_a1;
    void **cursor0;
    void **cursor1;
    void **cursor2;
    void *value0;
    void *value1;
    void *value2;

    count = M2C_FIELD(arg0, s32 *, 4);
    if (M2C_FIELD(arg0, s32 *, 8) == 0) {
        M2C_FIELD(arg0, s32 *, 8) = 1;
        var_a0 = 0;
        cursor0 = arg0 + 0xC;
        do {
            value0 = *cursor0;
            var_a0 += 1;
            if (value0 != NULL) {
                *cursor0 = (s32)value0 + (s32)arg0;
            }
            cursor0 += 1;
        } while (var_a0 < 7);
''' + LOOP.format(i='var_a1', n=1, at='0xC') + LOOP.format(i='var_a1', n=2, at='0x10') + '''    }
    return count;
}
'''

PLAIN = '''void f(void *arg0, s32 count) {
    s32 i;
    void **p;
    void *v;
    i = 0;
    p = arg0;
    if (i < count) {
        do {
            v = *p;
            i += 1;
            if (v != NULL) { *p = (s32)v + (s32)arg0; }
            p += 1;
        } while (i < count);
    }
}
'''

EDITS = [("return count;", "return (s32)*cursor0;"), ("        var_a0 = 0;\n        cursor0", "        var_a0 = 1;\n        cursor0"), ("var_a0 < 7", "var_a0 < 07"),
         ("var_a0 < 7", "var_a0 < 0"), ("var_a0 < 7", "var_a0 < 0x10"), ("cursor0 += 1;", "cursor0 += 2;"), ("(s32)value0 + (s32)arg0", "(s32)value0 + (s32)arg0 + 1"),
         ("(s32)value0 + (s32)arg0", "(s32)value1 + (s32)arg0"), ("(s32)arg0;", "(s32)arg1;"), ("var_a1 += 1;", "var_a1 += 2;"), ("var_a1 += 1;", "var_a1++;"),
         ("value0 != NULL", "value0"), ("value0 != NULL", "value0 != 0"), ("value0 != NULL", "value0 > 0"), ("if (var_a1 < count) {", "if (count > 0) {"),
         ("if (var_a1 < count) {", "if (0 < count) {"), ("if (var_a1 < count) {", "if (var_a1 < count) { x = 1;"), ("count;\n", "count;\n    count = 4;\n"),
         ("    }\n    return", "    } else { y = 2; }\n    return"), ("do { cursor1 = M2C_FIELD(arg0, void ***, 0xC); } while (0);", "cursor1 = M2C_FIELD(arg0, void ***, 0xC);"),
         ("do { var_a1 += 1; } while (0);", "var_a1 += 1;"), ("s32 var_a0;\n", ""), ("void **cursor2;\n", ""), ("(s32)arg0;", "&arg0;"), ("arg0 = ", "arg0 = "),
         ("cursor0 = arg0 + 0xC;", "cursor0 = arg0 + 0xC;\n        count = 3;"), ("var_a0 = 0;\n", "var_a0 = 0;\n        var_a1 = 5;\n"), ("M2C_FIELD(arg0, s32 *, 8) = 1;", "arg0 = 0;"),
         ("(s32)value0", "(void *)value0"), ("(s32)value0", "(u8 *)value0"), ("while (var_a0 < 7);", "while (var_a0 < 7) /* __repair_x */ ;"),
         ("        var_a0 = 0;", "        {\n            var_a0 = 0;\n        }")]
PLAIN_EDITS = [("i = 0;\n    p = arg0;", "p = arg0;\n    i = 0;"), ("v != NULL", "v"), ("i < count);", "i < 4);"), ("if (i < count) {", "if (count > 0) {"), ("p += 1;", "p++;"),
               ("i += 1;", "i++;"), ("void *v;", "void *v;\n    void *w;"), ("(s32)arg0", "(s32)p"), ("do {", "do { /* __repair_note */")]


def args(rng):
    k = rng.random()
    if k < .8:
        src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
        name = "load_bank"
    else:
        src = mutate(rng, PLAIN, PLAIN_EDITS, rounds=(0, 0, 1, 1, 2))
        name = "f"
    if rng.random() < .03:
        src = src.replace("do", "d0")
    if rng.random() < .03:
        src += "\nstatic inline void __repair_rebase(void);"
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"rebase_loop_helper.variants": args}
