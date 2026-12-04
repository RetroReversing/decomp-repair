"""Generators for gbi_stale_draft (tests/module_diff.py): the test file's m2c draft of a dotted-bar drawer (a cursor global, stale reads, two
`do` loops, one guarded) mutated in the places the module checks, and the macro form its own children take (for `loops`)."""
from decomprepair import gbi_stale_draft as module

from .common import mutate, test_constants

DRAFT = test_constants("gbi_stale_draft")["DRAFT"]
EDITS = [("gCursor += 8;", "gCursor = gCursor + 8;"), ("gCursor = temp_v1 + 8;", "gCursor = temp_v1 + 0x10;"), ("    gCursor = temp_v1;\n", ""), ("temp_v1 = gCursor + 8;", "temp_v1 = gCursor + 0x10;"),
         ("extern void *gCursor;", "extern s32 *gCursor;"), ("extern void *gCursor;", "extern Gfx *gCursor;"), ("extern void *gCursor;", "extern void * volatile gCursor;"), ("u32 arg2", "s32 arg2"),
         ("u32 arg2", "unsigned arg2"), ("var_t2_2 = 0;", "var_t2_2 = 1;"), ("var_t1_2 = arg0;", "var_t1_2 = arg1;"), ("    var_t2 = 0;\n", ""), ("s32 var_t1_2;", "u32 var_t1_2;"),
         ("var_t2_2 += 1;", "var_t2_2 += 2;"), ("arg2 != 0", "arg2 > 0"), ("arg2 != 0", "arg2 < 4"), ("} while (var_t2_2 < arg2);", "} while (var_t2_2 < arg1);"), ("M2C_FIELD(gCursor, s32 *, 8)", "M2C_FIELD(gCursor, s32 *, 0)"),
         ("temp_a1 = gCursor;", "temp_a1 = temp_v1;"), ("    do {", "    g();\n    do {"), ("temp_a0 = gCursor;", "temp_a0 = gCursor;\n    g(arg0);"), ("0xE7000000", "0xE6000000"), ("M2C_FIELD(temp_a0, s32 *, 4) = 0;", ""),
         ("temp_c = var_t1_2 + 2;", "temp_c = arg1 + 2;"), ("arg1 + 2", "arg2 + 2"), ("var_t1 += 5;", "var_t1 += 5;\n        arg0 = 1;"), ("gCursor", "sCursor"), ("draw_marks", "draw")]


def draft(rng):
    return mutate(rng, DRAFT, EDITS, rounds=(0, 0, 0, 1, 1, 2, 3))


def children_input(rng):
    """A macro-form function: the module's own child of a draft (what `loops` is handed first in `variants`)."""
    for _ in range(4):
        source = draft(rng)
        found = [t for f, t in module.variants(source, "draw_marks") if f == module.FAMILY]
        if found:
            return found[0]
    return DRAFT


def variants_args(rng):
    return [draft(rng), "draw_marks" if rng.random() < .95 else "nope", rng.choice(["", "", "typedef struct { s32 w0, w1; } Gfx;"])]


def loops_args(rng):
    return [draft(rng) if rng.random() < .3 else children_input(rng), "draw_marks" if rng.random() < .95 else "nope"]


FUNCTIONS = {"gbi_stale_draft.variants": variants_args, "gbi_stale_draft.loops": loops_args}
