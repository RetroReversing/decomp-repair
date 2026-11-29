"""Generators for lookup_loop_inline (tests/module_diff.py): the two-search slot table of tests/test_lookup_loop_inline.py, mutated."""
from . import common

SAVED = common.test_constants("lookup_loop_inline")["SAVED"]
FOR = SAVED.replace('''loop_2:
    if (''', '''    for (;;) {
    if (''').replace('''            goto loop_2;
        }
    } else {
        goto found_2;
    }
join_2:''', '''            continue;
        }
    } else {
        goto found_2;
    }
    break;
    }
join_2:''')

EDITS = [("slot_ids) + var_off_2", "other_ids) + var_off_2"), ("res_1 = var_cnt_1 | (temp_id & 0x80000000);", "res_1 = var_cnt_1;"), ("void put(s32);", "void put(s32);\nvoid find_entry(void);"),
         ("        put(slot);\n    }\n    goto skip_2;", "        put(slot);\n    }\n    put(slot);\n    goto skip_2;"), ("        put(slot);", "        put(temp_id);"), ("        *out = slot;", "        *out = temp_id_2;"),
         ("0xFF8", "0xFF0"), ("8U", "4U"), ("8U", "8"), ("var_cnt_2 >= 8U", "8U <= var_cnt_2"), ("var_cnt_1 >= 8U", "8U <= var_cnt_1"), ("u8 *)((char *)(&busy_flags) + var_off_2", "u16 *)((char *)(&busy_flags) + var_off_2"),
         ("var_off_1 = 0;\n", ""), ("var_cnt_2 = 0;\n", ""), ("    key_1 = temp_id & 0x7FFFFFFF;\n", ""), ("key_2 = temp_id_2 & 0x7FFFFFFF;", "key_2 = temp_id_2 & 0x7FFFFFF;"), ("key_2 = temp_id_2 & 0x7FFFFFFF;", "key_2 = temp_id & 0x7FFFFFFF;"),
         ("goto skip_2;", ""), ("skip_2:\n", ""), ("join_1:\n", ""), ("join_2:\n", ""), ("found_1: res_1", "found_1:\n    res_1"), ("goto join_1;", "goto join_2;"), ("    slot = res_1;", "    slot = res_1 + 0;"), ("    slot = res_2;", "    slot = res_2;\n    temp_id_2 = 0;"),
         ("    s32 slot;\n", "    s32 slot;\n    s32 slot2;\n"), ("    s32 slot;\n", "    u32 slot;\n"), ("    s32 temp_id;\n", "    u32 temp_id;\n"), ("    s32 temp_id;\n", "    register s32 temp_id;\n"), ("    s32 temp_id_2;\n", ""),
         ("    s32 res_1;\n", "    s32 res_1, res_3;\n"), ("temp_id = *(s32 *)((char *)(arg0) + 0);", "temp_id = *(s32 *)((char *)(arg0) + 0); slot = 3;"), ("temp_id_2 = *(s32 *)((char *)(arg0) + 8);", "temp_id_2 = arg0;"),
         ("    if (slot != -1) {\n        put(slot);\n    }", "    if (slot != -1) {\n        put(slot);\n    } else {\n        put(0);\n    }"), ("    if (slot != -1) {\n        *out = slot;\n    }", "    if (slot != -1)\n        *out = slot;\n"),
         ("    if (slot != -1) {\n        put(slot);\n    }", "    if (slot != -1) put(slot); else if (res_1) put(1);"), ("loop_1:", "    loop_1:"), ("loop_1:\n    if", "loop_1: if"), ("void f(void *arg0, s32 *out) {", "void f(void *arg0, s32 *out) {\n    volatile s32 vv;"),
         ("return;", "return;\nextra_label:\n"), ("f(void *arg0", "g(void *arg0"), ("var_cnt_1 += 1;", "var_cnt_1 += 2;"), ("var_off_1 += 0xFF8;", "var_off_1 += 8;"), ("res_1 = -1;", "res_1 = -2;"),
         ("goto found_1;", "goto found_2;"), ("} else {\n        goto found_1;", "} else {\n        goto found_1; "), ("s32 var_off_1;", "s32 var_off_1, var_off_9;")]


def args(rng):
    base = FOR if rng.random() < .25 else SAVED
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"lookup_loop_inline.variants": args}
