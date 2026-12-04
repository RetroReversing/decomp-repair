"""Generators for search_exit_loop_repairs (tests/module_diff.py): the three loop shapes and the sentinel/byte-guard repair of
tests/test_unworked_repairs_d.py and tests/test_search_exit_loop_repairs.py, with conditions, steps and rows varied."""
import random

from modgen.common import mutate

FOUND = '''void f(s32 arg0) {
    char *var_a1;
    s32 var_v1;

    var_v1 = 0;
    var_a1 = &D;
    G = arg0;
    H = 0;
    while (*(s16 *)var_a1 != arg0) {
        var_v1 += 1;
        var_a1 += 2;
        if (var_v1 >= 0x20U) {
            return;
        }
    }
    H = var_v1;
}
'''
FOUND_EDITS = [("    H = var_v1;\n}", "    if (H) {\n        g();\n    }\n}"), ("var_v1 >= 0x20U", "(var_v1 >= 0x20U"), ("var_v1 >= 0x20U", "!(var_v1 < 0x20U)"),
               ("var_v1 >= 0x20U", "var_v1 && var_v1"), ("return;", "return 3;"), ("return;", "return;\n            ;"), ("    H = var_v1;\n", "    H = var_v1;\n    return 1;\n"),
               ("        var_a1 += 2;\n", "        var_a1 += 2;\n        g();\n"), ("        var_a1 += 2;\n", "        var_a1 += 2; break;\n"),
               ("*(s16 *)var_a1 != arg0", "!(*(s16 *)var_a1 == arg0)"), ("*(s16 *)var_a1 != arg0", "(*(s16 *)var_a1 != arg0"), ("    H = var_v1;\n", "    goto x;\n    H = var_v1;\n"),
               ("while (", "while  ("), ("    H = 0;\n", "    H = 0; /* c */\n"), ("        var_v1 += 1;\n", "        var_v1 += 1; /* c */\n"), ("void f", "s32 f"),
               ("        if (var_v1", "        return;\n        if (var_v1"), ("while (", "while 1 (")]

SHARED = '''s32 f(s32 arg0, s32 arg1, s32 arg2) {
    s32 var_a3;
    s32 var_v0;
    u16 temp_v1;

    var_a3 = 1;
    var_v0 = 1 & 0xFF;
    for (;;) {
        temp_v1 = M2C_FIELD(((var_v0 * 2) + arg0), u16 *, 0x138);
        if ((temp_v1 & 0xFF) != (arg1 & 0xFF)) {
            var_a3 += 1;
            goto block_8;
        }
        if ((temp_v1 >> 8) == (arg2 & 0xFF)) {
            break;
        }
        var_a3 += 1;
block_8:
        var_v0 = var_a3 & 0xFF;
        if ((u32) (var_a3 & 0xFF) >= 0x1EU) {
            return 0;
        }
    }
    return 1;
}
'''
SHARED_EDITS = [("goto block_8;", "goto block_9;"), ("var_a3 += 1;\n            goto", "var_a3 += 2;\n            goto"), ("0x1EU", "0x20U"), ("return 0;", "return -1;"),
                ("return 1;", "return var_a3;"), ("            break;", "            g();\n            break;"), ("(u32) (var_a3 & 0xFF) >= 0x1EU", "((u32) (var_a3 & 0xFF) >= 0x1EU"),
                ("block_8:", "block_8:\n        g();"), ("goto block_8;", "goto block_8; goto block_8;"), ("for (;;)", "for (;1;)"), ("(temp_v1 & 0xFF) != (arg1 & 0xFF)", "(temp_v1 & 0xFF) != (arg1 & 0xFF) && x"),
                ("var_v0 = var_a3 & 0xFF;", "var_v0 = var_a3 & 0xFF; /* c */"), ("        var_a3 += 1;\nblock_8:", "        var_a3 += 1; continue;\nblock_8:"), ("temp_v1 = M2C", "temp_v1 = h(); temp_v1 = M2C")]

BREAK = '''s32 f(s32 *arg0, s32 arg1) {
    s32 i;
    s32 t;

    i = 0;
    for (;;) {
        t = i;
        i += 1;
        if (arg0[t] == arg1) {
            break;
        }
        if (i >= 8) {
            return -1;
        }
    }
    return t;
}
'''
BREAK_EDITS = [("i >= 8", "i >= 9"), ("return -1;", "return 0;"), ("return t;", "return t + 1;"), ("        i += 1;\n", "        i += 1;\n        if (x) { continue; }\n"), ("arg0[t] == arg1", "(arg0[t] == arg1"),
               ("        t = i;\n", "        t = i;\n        g(t);\n"), ("for (;;)", "while (1)"), ("            break;", "            goto out;"), ("i >= 8", "!(i < 8)"), ("i >= 8", "i")]

SENTINEL = """void f(s32 key) {
    u32 index;
    index = 0;
    do {
        if (matches(index, key)) {
            key = index;
            goto found;
        }
        ++index;
    } while (index < 4U);
    key = index;
    index = -1U;
found:
    if (key != -1) {
        if ((u8)(*(u8 *)((u8 *)&levels + (key * 0x10)) << 1) == 4) hit(key);
    }
}
"""
SENTINEL_EDITS = [("found:", "goto found;\nfound:"), ("matches(index, key)", "matches(index, &key)"), ("(key * 0x10)", "(key * 16)"), ("(key * 0x10)", "(other * 0x10)"),
                  ("u32 index;", "s32 index;"), ("void f(s32 key)", "void f(u32 key)"), ("index < 4U", "index < 4"), ("index = -1U;", "index = -1;"), ("== 4)", "== 5)"),
                  ("hit(key);", "hit(key); /* c */"), ("<< 1) ==", "<< 2) =="), ("            key = index;\n            goto found;", "            goto found;"),
                  ("    key = index;\n    index = -1U;", "    index = -1U;"), ("++index;", "++index; ++index;"), ("if ((u8)", "if ((u16)"), ("if (key != -1)", "if (key != 0)"),
                  ("(u8 *)&levels", "(u8 *)&index"), ("do {", "do { /* c */")]
ROWS = [
    ('<', 'addiu $a0, $zero, -1', ''),
    (' ', 'move $s0, $a0', 'move $s0, $a0'),
    (' ', 'lbu $v0, 8($s0)', 'lbu $v0, 8($s0)'),
    ('i', 'addiu $v1, $zero, 2', 'addiu $v1, $zero, 4'),
    ('>', '', 'sll $v0, $v0, 1'),
    (' ', 'andi $v0, $v0, 0xff', 'andi $v0, $v0, 0xff'),
]
ROW_EDITS = [("$a0", "$a1"), ("$a0", "$a4"), ("$s0", "$s8"), ("lbu $v0", "lbu $t0"), ("$zero, 2", "$zero, 3"), ("$zero, 4", "$zero, 5"), ("sll $v0, $v0, 1", "sll $v0, $v0, 2"),
             ("andi $v0, $v0, 0xff", "andi $v0, $v0, 0xfe"), ("-1", "-2"), ("addiu $a0, $zero, -1", "ori $a0, $zero, -1")]


def mutate_rows(rng):
    rows = [list(r) for r in ROWS]
    for _ in range(rng.choice([0, 0, 0, 0, 1])):
        i = rng.randrange(len(rows))
        j = rng.choice([1, 2])
        old, new = rng.choice(ROW_EDITS)
        rows[i][j] = rows[i][j].replace(old, new, 1)
    if rng.random() < .05:
        rows = rows[rng.randrange(1, 3):]
    if rng.random() < .05:
        rows = rows[:-rng.randrange(1, 3)]
    return [tuple(r) for r in rows]


def variants_args(rng):
    base, edits = rng.choice([(FOUND, FOUND_EDITS), (SHARED, SHARED_EDITS), (BREAK, BREAK_EDITS)])
    return [mutate(rng, base, edits, (0, 0, 0, 1, 1, 2)), "f"]


def sentinel_args(rng):
    return [mutate(rng, SENTINEL, SENTINEL_EDITS, (0, 0, 0, 0, 1, 1, 2)), rng.choice(["f"] * 20 + ["g"]), mutate_rows(rng)]


FUNCTIONS = {"search_exit_loop_repairs.variants": variants_args, "search_exit_loop_repairs.sentinel_byte_guard_variants": sentinel_args}
