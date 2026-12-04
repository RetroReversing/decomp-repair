"""Generators for entry_scheduling_scope (tests/module_diff.py): the ray test's head from the module's own test, mutated."""
from modgen.common import mutate, test_constants

SOURCE = test_constants("entry_scheduling_scope")["SOURCE"]
EDITS = [("    cursor = list;\n", "    cursor = pick(list);\n    end.y = 0;\n"), ("    cursor = list;\n", ""),
         ("    end.y = start[1] + (dir[1] * dist);\n", ""), ("    dist = span;", "    do { dist = span; } while (0);"),
         ("f32 dist;", "f32 dist;\n    f32 tmp;"), ("u8 flag", "s16 flag"), ("u8 flag", "unsigned char flag"), ("u8 flag", "s32 flag"),
         ("*dir * dist", "dist * *dir"), ("f32 dist;", "float dist;"), ("(*dir * dist)", "(*dir * span)"),
         ("    end.x = ", "    tmp = dist;\n    end.x = "), ("    dist = span;\n", "    dist = span;\n    dist = dist;\n"),
         ("    cursor = list;\n", "    cursor = list;\n    flag = 1;\n"), ("void **list,", "void **list, s32 n,"),
         ("void *skip)", "void *skip, u16 half)"), ("return dist < span;", "return dist < span + flag + half;"),
         ("    f32 dist;\n", "    f32 dist;\n    s32 k = 0;\n"), ("cast", "pick"), ("    f32 dist;\n", "#ifdef X\n    f32 dist;\n#endif\n"),
         ("dist = span;", "volatile_ = 1;"), ("dist = span;", "dist = f(span);"), ("    cursor = list;\n", "    label:\n    cursor = list;\n"),
         ("end.x = *start", "end.x = (*start)"), ("end.x = *start + (*dir * dist);", "end.x = (*start * dist);")]


def variants(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 2, 3))
    return [src, "cast" if rng.random() < .95 else "pick"]


FUNCTIONS = {"entry_scheduling_scope.variants": variants}
