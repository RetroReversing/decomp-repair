"""Generators for nested_exit_loop_ladder (tests/module_diff.py): the goto ladder of tests/test_nested_exit_loop_ladder.py, mutated."""
from . import common

LADDER = common.test_constants("nested_exit_loop_ladder")["LADDER"]

EDITS = [("goto block_7;", "break;"), ("block_7", "next_1"), ("hits(var_s3, var_s2) == 0", "hits(var_s3, var_s2) == 0 && x"), ("var_v0 = 1;\n                        if", "if"),
         ("return var_v0;", "return var_v0 + 1;"), ("var_v0 = 0;\n", "var_v0 = 0;\n        foo();\n"), ("var_s2 >= rightCount", "var_s2 > rightCount"),
         ("var_s2 >= rightCount", "var_s2 == rightCount"), ("rightCount != 0", "rightCount"), ("for (;;) {\n        var_v0", "while (1) {\n        var_v0"),
         ("var_s2 += 1;", "var_s2 += 1; bar();"), ("int var_v0;", "int var_v0;\n    int var_v1;"), ("return var_v0;", "return var_s2;"),
         ("var_v0 = 1;\n                    if", "var_v0 = 2;\n                    if"), ("hits(var_s2, var_s3) == 0", "hits(var_s2, var_s3) < 0"),
         ("var_s3 = 0;\n", "var_v0 = 0;\n    var_s3 = 0;\n"), ("                    break;\n                }", "                    break;\n                }\n                z();"),
         ("(var_s3 < leftCount)", "((var_s3 < leftCount))"), ("hits(var_s3, var_s2) == 0", "!hits(var_s3, var_s2)")]


def args(rng):
    src = common.mutate(rng, LADDER, EDITS, rounds=(0, 0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["pairHits"] * 15 + ["other"])]


FUNCTIONS = {"nested_exit_loop_ladder.variants": args}
