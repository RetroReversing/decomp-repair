"""Generators for guard_ladder_early_exit (tests/module_diff.py): the tests' nested-guard ladder and its prefix form, mutated."""
from .common import mutate

DRAFT = """void update(Obj *arg0) {
    s32 temp;

    if (gActor != NULL) {
        if (gMode == 0) {
            if (gActor->state != 0xFFFF) {
                if ((gBusy == 0) && ((u32) gLevel >= 2U)) {
                    if (gActor->kind != 0xC8) {
                        goto block_6;
                    }
                    temp = arg0->timer - 1;
                    arg0->timer = temp;
                    return;
                }
                goto block_7;
            }
            goto block_6;
        }
        goto block_7;
    }
block_6:
block_7:
    gTimer = 0;
}
"""

PREFIXED = """void update(Obj *arg0) {
    s32 level;

    if (gTarget != NULL) {
        if (M2C_FIELD(gTarget, u16 *, 0x6A) == 0xFFFF) {
            arg0->timer = 0xFFFF;
            return;
        }
        level = 0x80 - distance(gTarget);
        arg0->level = level;
        if (level > 0) {
            if (M2C_FIELD(gTarget, u16 *, 0x6A) != 0xFFFF) {
                if (gTarget == NULL) {
                    goto block_7;
                }
                arg0->timer = 9;
                return;
            }
            goto block_8;
        }
        goto block_7;
    }
block_7:
block_8:
    arg0->timer = 0xFFFF;
}
"""

SINGLE = """void f(s32 a) {
    if (a > 0) {
        if (a == 3) {
            goto out;
        }
        g(a);
        return;
    }
out:
    g(0);
}
"""

E1 = [
    ("                    arg0->timer = temp;\n", "                    arg0->timer = temp;\n                    if (temp) { goto block_6; }\n"),
    ("    gTimer = 0;\n", "    gTimer = 0;\nlast:\n    gTimer = 1;\n"),
    ("void update", "int update"),
    ("gMode == 0", "gMode == 0 && gX"),
    ("gMode == 0", "!gMode"),
    ("gMode == 0", "(gMode)"),
    ("(gBusy == 0) && ((u32) gLevel >= 2U)", "gBusy == 0 || gLevel"),
    ("(gBusy == 0) && ((u32) gLevel >= 2U)", "!(gBusy)"),
    ("(gBusy == 0) && ((u32) gLevel >= 2U)", "gBusy ? 1 : gLevel"),
    ("(gBusy == 0) && ((u32) gLevel >= 2U)", "(gBusy)"),
    ("gActor != NULL", "gActor"),
    ("gActor != NULL", "!(gActor == NULL)"),
    ("gActor != NULL", "(s32) gA != 0"),
    ("                    return;\n", "                    return 1;\n"),
    ("                    return;\n", "                    g();\n"),
    ("    s32 temp;\n", "    s32 temp;\n    s32 buf[4];\n"),
    ("                    temp = arg0->timer - 1;\n", "                    s32 q = arg0->timer - 1;\n                    temp = q;\n"),
    ("            goto block_6;\n        }\n        goto block_7;", "            goto block_6;\n        }\n        goto block_9;"),
    ("    gTimer = 0;\n", "    gTimer = 0;\n    return;\n"),
    ("    gTimer = 0;\n", "    case 1:\n    gTimer = 0;\n"),
    ("    gTimer = 0;\n", "    { gTimer = 0; }\n"),
    ("    gTimer = 0;\n", "    if (x) { gTimer = 0; }\n    return;\n"),
    ("    gTimer = 0;\n", ""),
    ("block_6:\nblock_7:\n", "block_6:\nblock_7:\nblock_8:\n"),
    ("block_6:\nblock_7:\n", "block_6:\n    ;\nblock_7:\n"),
    ("    if (gActor != NULL) {", "    gInit = 1;\n    if (gActor != NULL) {"),
    ("    if (gActor != NULL) {", "      if (gActor != NULL) {"),
    ("        if (gMode == 0) {\n", "        if (gQ == 3) goto block_6;\n        if (gMode == 0) {\n"),
    ("        if (gMode == 0) {\n", "        if (gQ == 3) { goto block_7; }\n        if (gMode == 0) {\n"),
    ("            goto block_6;\n        }\n", "            goto block_6;\n        } else {\n            g();\n        }\n"),
]
E2 = [
    ("        level = 0x80 - distance(gTarget);\n", "        s32 k;\n        level = 0x80 - distance(gTarget);\n"),
    ("        level = 0x80", "        block_7:\n        level = 0x80"),
    ("                if (gTarget == NULL) {\n                    goto block_7;\n                }\n", ""),
    ("        goto block_7;\n    }", "        goto block_9;\n    }"),
    ("level > 0", "level > 0 && gT"),
    ("level > 0", "level"),
    ("arg0->timer = 9;\n                return;", "arg0->timer = 9;"),
    ("            arg0->timer = 0xFFFF;\n            return;", "            arg0->timer = 0xFFFF;\n            goto block_8;"),
    ("void update", "int update"),
    ("    arg0->timer = 0xFFFF;\n}", "    arg0->timer = 0xFFFF;\n    return;\n}"),
    ("        arg0->level = level;\n", "        arg0->level = level;\n        switch (level) { case 1: g(); }\n"),
    ("        arg0->level = level;\n", ""),
    ("gTarget != NULL", "gTarget != NULL && gX"),
]
E3 = [
    ("a > 0", "a > 0 || b"),
    ("        g(a);\n        return;", "        g(a);"),
    ("            goto out;", "            goto out;\n        }\n        if (a == 4) {\n            goto out;"),
]


def args(rng):
    r = rng.random()
    if r < .5:
        src, name = mutate(rng, DRAFT, E1, rounds=(0, 0, 1, 1, 2)), "update"
    elif r < .85:
        src, name = mutate(rng, PREFIXED, E2, rounds=(0, 0, 1, 1, 2)), "update"
    else:
        src, name = mutate(rng, SINGLE, E3, rounds=(0, 1, 1, 2)), "f"
    if rng.random() < .04:
        name = "g"
    return [src, name]


FUNCTIONS = {"guard_ladder_early_exit.variants": args}
