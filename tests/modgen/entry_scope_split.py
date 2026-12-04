"""Generators for entry_scope_split (tests/module_diff.py): the module's own source (a wrapped run with a pointer chain and a
product sum beside a copy) mutated."""
from modgen.common import mutate, test_constants

SOURCE = test_constants("entry_scope_split")["SOURCE"]
EDITS = [("    walk = list;\n", ""), ("    cursor = walk;\n", ""), ("    } while (0);\n", "    } while (1);\n"), ("    do {\n    dist", "    dist"),
         ("void **, 0x20)", "void, 0x20)"), ("void **, 0x58)", "void *, 0x58)"), ("(M2C_FIELD(dir, f32 *, 8) * dist) + M2C_FIELD(start, f32 *, 8)", "M2C_FIELD(start, f32 *, 8) + (M2C_FIELD(dir, f32 *, 8) * dist)"),
         ("    f32 dist;\n", "    s32 dist;\n"), ("    f32 dist;\n", ""), ("    walk = list;\n", "    walk = list;\n    cursor = walk;\n"),
         ("end.x = *start + (*dir * dist);", "end.x = (*start * span) + dist;"), ("    gA = 0;\n", "    f(1);\n"), ("    void *head;", "    void *head;\n    void *p;"),
         ("    cursor = walk;\n    head", "    head"), ("    head = M2C", "    head.v = M2C"), ("walk, void **, 0x20", "walk, void **, 0x20 + 4"),
         ("    dist = span;\n", "    dist = span;\n    asm(\"x\");\n"), ("cast", "pick"), ("    end.z = (", "    #pragma x\n    end.z = (")]


def variants(rng):
    return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2)), "cast" if rng.random() < .96 else "pick"]


FUNCTIONS = {"entry_scope_split.variants": variants}
