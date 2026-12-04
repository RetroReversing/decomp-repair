"""Generators for arity_drop_store_step (tests/module_diff.py): the scene init of tests/test_arity_drop_store_step.py with mutations."""
from .common import mutate, test_constants

_C = test_constants("arity_drop_store_step")
SOURCE, CALLEES = _C["SOURCE"], _C["CALLEES"]
EDITS = [
    ("void notify(s32, s32, s32, ...);", "void notify(s32, s32, s32, s32);"), ("void notify(s32, s32, s32, ...);", "void notify(s32, s32, s32);"), ("void notify(s32, s32, s32, ...);", "void notify();"),
    ("arg0->next = 14;", "arg0->next = id;"), ("    tick();\n", "    tick(id);\n"), ("0, id + 1);", "0, id);"), ("0, id + 1);", "0, next(id));"), ("0, id + 1);", "0, id - 1);"),
    ("0, id + 1);", "0, id + 0x10);"), ("0, id + 1);", "0, id + 1, id + 2);"), ("gCounter = id + 1;", "gCounter = id + 1; gOther = id + 1;"), ("gCounter = id + 1;", "gCounter += id + 1;"),
    ("        arg0->next = 14;\n", "        arg0->next = 14;\n        notify(1, 2, 3, arg0->next);\n"), ("if (id == 0)", "if (id != 0)"), ("if (id == 0)", "if (id)"), ("if (id == 0)", "if (!id)"),
    ("id = arg0->state;", "id = next();"), ("id = arg0->state;", "id = id + 1;"), ("id = gCounter;", "id = gCounter + id;"), ("        id = gCounter;\n", "        arg0->x = id;\n        id = gCounter;\n"),
    ("    tick();\n", "    tick();\n    id = 1;\n"), ("s32 id;", "s32 id;\n    s32 other;"), ("id + 470", "id + 0x1D6"), ("notify(arg0->slot", "notify (arg0->slot"), ("id + 1);\n        arg0->next", "id +1);\n        arg0->next"),
    ("gCounter = id + 1;", "gCounter = id+1;"), ("0xDAA, 0, id", "0xDAA, 0 /* c */, id"), ("void scene(", "void notify(s32, s32, s32, s32);\nvoid scene("),
]
CALLEE_EDITS = [("s32 a, s32 b, s32 c", "s32 a, s32 b"), ("s32 a, s32 b, s32 c", "void"), ("s32 a, s32 b, s32 c", "s32 a, s32 b, s32 c, s32 d"), ("void notify", "void other"),
                ("}\n", "}\nvoid notify(s32 a) {\n}\n"), ("s32 a", "s32 (*a)[4]")]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 2, 2, 3))
    callees = mutate(rng, CALLEES, CALLEE_EDITS, rounds=(0, 0, 0, 1)) if rng.random() < .93 else ""
    return [src, "scene" if rng.random() < .97 else "nope", callees]


FUNCTIONS = {"arity_drop_store_step.variants": args}
