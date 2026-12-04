"""Generators for arm_operand_share (tests/module_diff.py): the display-list interpreter of tests/test_arm_operand_share.py, mutated
(a leaking pointer, one site, indexes that are not constant, calls in the word, gotos, name clashes) so each family and refusal occurs."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("arm_operand_share")["SOURCE"]
EDITS = [("                if (c) {\n                    dl->w0 = 5;\n                }\n", ""), ("            break;\n        default:", "            dl->w1 = 1;\n            break;\n        default:"),
         ("c = (cmd[-4] << 24) | (cmd[-3] << 16) | (cmd[-2] << 8) | cmd[-1];", "c = 0;"), ("cmd[-4]", "cmd[n]"), ("cmd[-3]", "cmd[n]"), ("cmd[-2]", "cmd[n]"),
         ("| cmd[5];", "| g(cmd[5]);"), ("| cmd[-1];", "| g(cmd[-1]);"), ("c = (cmd[2]", "c = (cmd [ 2 ]"), ("cmd[5]", "cmd[0x5]"), ("<< 24", "<< 0x18"),
         ("(cmd[2] << 24)", "(cmd[2] << 24) + 1"), ("(cmd[3] << 16)", "(cmd[3] < 16)"), ("    s32 n;\n", "    s32 n;\n    s32 c0;\n"), ("    u32 c;\n", "    u32 c;\n    int c_op0;\n"),
         ("dl = gfx++;", "goto out; dl = gfx++;"), ("    Gfx *dl;\n", "    Gfx *dl;\n    Gfx *dl2;\n"), ("    Gfx *dl;\n", "    Gfx *dl, *dl2;\n"),
         ("                dl = gfx++;\n                n = cmd[1];", "                n = cmd[1];\n                dl = gfx++;"), ("dl->w1 = c;", "dl->w1 = c; dl = 0;"),
         ("n = cmd[-5];", "n = cmd[-5] + 1;"), ("                n = cmd[1];\n", "                n = cmd[1];\n                q = h(n);\n"),
         ("cmd += 6;\n            {", "cmd += 6;\n            n = 1;\n            {"), ("    for (;;) {", "    asm(\"nop\");\n    for (;;) {"), ("&dl", "&dl"),
         ("(cmd[-4] << 24)", "(cmd[-4] << 24) /* c */"), ("c = (", "c = ("), ("dl = gfx++;\n                if (c)", "dl = gfx++;\n                f(&dl);\n                if (c)")]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 25 + ["missing"]), rng.choice(["typedef int s32;", "typedef int s32;", "", "extern int c0;"])]


FUNCTIONS = {"arm_operand_share.variants": args}
