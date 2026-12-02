"""Generators for element_pointer_direct_index (tests/module_diff.py): the sources of tests/test_element_pointer_direct_index.py,
mutated so the repair fires and is refused on the same inputs the tests probe."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

CONST = test_constants("element_pointer_direct_index")
SOURCES = [("f", CONST["SOURCE"]), ("g", CONST["VERTS"]), ("f", CONST["LOADER"])]
EDITS = [("ent->t = t;", "ent->t = g(t);"), ("ent->t = t;", "gCount++;\n            ent->t = t;"), ("ent->obj = obj;", "ent->obj = ent;"),
         ("    Rec *ent;\n", "    Rec *ent; Rec *other;\n"), ("    Rec *ent;\n", "    Rec *ent;\n\n    ent = &gRecs[0];\n"),
         ("vt->flag = 0;", "gBase++;\n        vt->flag = 0;"), ("vt->flag = 0;", "vt->flag = k++;"), ("[gBase + k];", "[next(k)];"),
         ("gSlots[gCount].data = 0;", "obj->data = 0;"), ("    obj->data = dst;\n", "    obj->data = dst;\n    gCount = next();\n"),
         ("load(obj, 0)", "load(obj, next())"), ("load(obj, 0)", "load(obj, 0) + load(obj, 1)"), ("ent->kind = 1;", "*ent = x;"),
         ("ent->kind = 1;", "f(*ent);"), ("gCount++;", "gCount++;\n        ent->kind = 2;\n"), ("&gRecs[gCount]", "&gRecs[gCount + 1]"),
         ("&gRecs[gCount]", "&gRecs[1][gCount]"), ("&gRecs[gCount]", "&gRecs[0x10]"), ("&gRecs[gCount]", "&gRecs.a[gCount]"),
         ("ent", "p"), ("Rec *ent;", "Rec *ent;\n    Rec *ent2;"), ("ent->t", "ent ->  t"), ("}\n", "}"), ("ent->obj = obj;", "ent->obj = &gRecs[gCount];"),
         ("ent->kind = 1;", "*ent = 1; ent->kind = 1;"), ("vt->tc[0]", "*vt"), ("gBuf][", "gBuf] ["), ("{\n", "{\n#if 1\n")]


def args(rng):
    name, src = rng.choice(SOURCES)
    src = mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .15 and "ent" in src:  # a second pointer, to reach the "every dereference" child
        src = src.replace("ent->t = t;", "*ent = t;", 1)
    return [src, rng.choice([name] * 20 + ["nope"]), "", rng.random() < .85]


FUNCTIONS = {"element_pointer_direct_index.variants": args}
