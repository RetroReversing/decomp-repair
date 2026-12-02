"""Generators for switch_shared_tail_chain (tests/module_diff.py): the update function of tests/test_switch_shared_tail_chain.py,
mutated by the cases its tests probe (the head assignment, a changed test, arms falling through, a break in the tail, no default)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("switch_shared_tail_chain")["SOURCE"]
EDITS = [("    kind = obj->kind;\n    switch (kind)", "    switch ((kind = obj->kind))"), ("!= 0x23", "== 0x23"), ("!= 0x23", "!= 0x30"),
         ("obj->kind != 0x23", "obj->mode != 0x23"), ("value = obj->pos + 4;\n        goto block_4;", "value = obj->pos + 4;"),
         ("reset(obj);", "reset(obj);\n                break;"), ("        default:\n", ""), ("        obj->pos = value;\n        if", "        if"),
         ("block_4:\n", "obj->pos = value;\nblock_4:\n"), ("        goto block_4;", "        obj->pos = value; goto block_4;"),
         ("0x22", "0x21"), ("0x22", "34"), ("0x22", "042"), ("0x22", "0x22UL"), ("0x20", "0x23"), ("case 0x20:\n", "case 0x20:\n        case 7:\n"),
         ("    switch (kind) {", "    switch (kind + 1) {"), ("kind = obj->kind;", "kind = f(obj);"), ("block_4", "tail"), ("goto block_4;", "goto block_4; break;"),
         ("        goto block_4;", "        g(); goto block_4;"), ("        value = obj->pos + 2;", "        if (x) value = 2;"),
         ("    s32 kind;\n", "    s32 kind; volatile s32 w;\n"), ("      /* irregular */", "/* irregular */"), ("case 0x23:", "case 0x23: case 0x24:"),
         ("    }\n}\n", "    }\n    switch (kind) { case 1: a(); }\n}\n"), ("(Obj *obj)", "(Obj *obj, s32 n)"), ("kind", "(kind)")]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["update"] * 25 + ["nope"])]


FUNCTIONS = {"switch_shared_tail_chain.variants": args}
