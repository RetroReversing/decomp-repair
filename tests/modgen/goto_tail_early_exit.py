"""Generators for goto_tail_early_exit: the module's own test sources (draft, value return, guard holding the tail), mutated."""
import ast
from pathlib import Path

from .common import mutate

_tree = ast.parse((Path(__file__).resolve().parent.parent / "test_goto_tail_early_exit.py").read_text())
DRAFT = next(n.value.value for n in _tree.body if isinstance(n, ast.Assign) and n.targets[0].id == "DRAFT")
FIND = """s32 find(s32 a) {
    if (a > 0) {
        if (a == 3) goto none;
        if (a == 5) goto none;
        work(a);
        return 1;
    }
none:
    return 0;
}
"""
SPAWN = """void spawn(Obj *arg0) {
    if (level >= 6U) {
        if (gBusy != 0) {
            arg0->timer = 0;
            return;
        }
        if (gPlayer == NULL) {
            goto block_7;
        }
        arg0->timer += 1;
        return;
    }
block_7:
    arg0->timer = 0;
}
"""
EDITS = [("        return;\n    }\nblock_3", "    }\nblock_3"), ("    temp_s1 = look(arg0);\n", "    temp_s1 = look(arg0);\n    if (!arg0) goto block_3;\n"),
         ("    arg0->dead = 1;\n", "    arg0->dead = 1;\nagain:\n    kill(arg0);\n"), ("void update", "s32 update"), ("goto block_3;", "{ goto block_3; }"),
         ("< 0x2001U", "< 0x2001U ? 1 : 0"), ("(arg0->x, arg0->y)", "(arg0->x, arg0->y) && q"), ("    s16 temp_s1;\n", "    s16 temp_s1;\n    s32 z = 1;\n"),
         ("gShip->vx += 1;", "gShip->vx += 1; return;"), ("== 0xFFFF", "= 0xFFFF"), ("block_3:", "block_3: "), ("arg0->dead = 1;", "arg0->dead = 1; return;"),
         ("            arg0->timer = 0;\n            return;", "            arg0->timer = 1;\n            return;"), ("goto block_7", "goto block_8"),
         ("level >= 6U", "(a, level >= 6U)"), ("a > 0", "a > 0 || a < -3"), ("        return 1;\n", "        return;\n"), ("return 0;", "case 1: return 0;"),
         ("        work(a);", "        s32 q = 2;\n        work(a);"), ("if (a == 5) goto none;", "if (a == 5) goto none; else x();"), ("    }\nnone:", "    }\n  none:")]


def args(rng):
    base, nm = rng.choice([(DRAFT, "update"), (DRAFT, "update"), (FIND, "find"), (SPAWN, "spawn")])
    return [mutate(rng, base, EDITS, (0, 0, 1, 1, 2)), rng.choice([nm] * 9 + ["g"])]


FUNCTIONS = {"goto_tail_early_exit.variants": args}
