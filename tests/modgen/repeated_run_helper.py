"""Generators for repeated_run_helper (tests/module_diff.py): the page-chain walk of tests/test_repeated_run_helper.py with the run
written out at two or more places, mutated so status helpers, pointer arguments and moved scalars all occur."""
from . import common

SOURCE = common.test_constants("repeated_run_helper")["SOURCE"]

EDITS = [("return 3;", "return 5;"), ("return 3;", "return 0;"), ("return 3;", "return err2;"), ("return err;", "return -1;"), ("u8 cached;", "u8 cached;\n    s32 extra;"),
         ("cached = 0xFF;", "cached = 0xFF;\n    extra = 1;"), ("count -= 8;", "count -= 8;\n        extra += 1;"), ("link = chain.next[link.slot];", "link = chain.next[link.slot];\n        count += 0;"),
         ("s32 walk(s32 *limit, s32 count)", "static s32 walk(s32 *limit, s32 count)"), ("s32 walk(s32 *limit, s32 count)", "void walk(s32 *limit, s32 count)"),
         ("s32 err;", "s32 err;\n    s32 err2;"), ("if (count > 0) {", "if (count > 1) {"), ("while (count >= 8) {", "do {"), ("if (link.table != cached) {", "if (link.table != cached) {\n            goto x;"),
         ("return count;", "return err;"), ("s32 walk", "s32 *walk"), ("*limit", "limit[0]"), ("u8 cached;", "u8 cached[2];"), ("Chain chain;", "Chain chain[2];"),
         ("return err;\n            }\n        }\n        link", "return err;\n            }\n        }\n        err = 0;\n        link"), ("count = 0;", "count = 0;\n        cached = 1;"),
         ("cached = link.table;", "cached = link.table; /* c */"), ("&chain", "&chain + 0"), ("link.slot >= *limit", "link.slot >= *limit || cached")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["walk"] * 15 + ["other"])]


FUNCTIONS = {"repeated_run_helper.variants": args}
