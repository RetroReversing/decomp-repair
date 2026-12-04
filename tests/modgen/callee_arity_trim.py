"""Generators for callee_arity_trim (tests/module_diff.py): the sources and callee definitions of tests/test_callee_arity_trim.py
(both samples) with mutations: evaluated arguments, prototypes, duplicate/absent definitions, array-pointer parameters."""
import random

from decomprepair.callee_arity_trim import variants as _variants

from .common import mutate, test_constants

_C = test_constants("callee_arity_trim")
SOURCE, CALLEES = _C["SOURCE"], _C["CALLEES"]
PROTO_SRC = ("void draw(u8 *, s32, s32, s32);\nvoid none(s32, s32);\nvoid odd(s32, ...);\n"
             "s32 load(u8 *buf, s32 count) {\n    draw(buf, 1, 2, count);\n    none(count, count);\n    return count;\n}\n")
PROTO_CALLEES = "void draw(Model *m, s8 (*box)[4], Tri *tri) {\n    m->x = 1;\n}\nvoid none(void) {\n}\n"

EDITS = [
    ("speed(arg0, temp_a1)", "speed(arg0, next(temp_a1))"), ("speed(arg0, temp_a1)", "speed(arg0, temp_a1, 3)"), ("asset(arg0, idx, temp_a2, temp_a1)", "asset(arg0, idx, 0x10, -1u)"),
    ("play(idx + 1, temp_a1)", "play(idx + 1, temp_a1, temp_a2)"), ("tick", "tock"), ("  speed(", "  // speed(1, 2)\n  speed("), ("void tick(void *arg0, s32 idx)", "void speed(void *, s32);\nvoid tick(void *arg0, s32 idx)"),
    ("speed(arg0", "speed (arg0"), ("temp_a2, temp_a1)", "temp_a2 + 1, temp_a1)"), ("void *temp_a2;", "void *temp_a2; speed(arg0, 1, 2);"),
    ("draw(buf, 1, 2, count)", "draw(buf, 1, 2, count + 1)"), ("void odd(s32, ...);", "void odd(s32, s32);"), ("none(count, count)", "none(count)"),
    ("void draw(u8 *, s32, s32, s32);", "void draw(u8 *, s32 (*)(s32, s32), s32, s32);"), ("void none(s32, s32);", "void none();"),
]
CALLEE_EDITS = [
    ("void speed(void *actor)", "void speed(void)"), ("void speed(void *actor) {\n    use(actor);\n}", ""), ("void play(", "void speed(void *a, s32 b);\nvoid play("),
    ("void asset(void *actor, s32 index)", "void asset(void *actor, s32 index, s32 more, s32 more2)"), ("void none(void)", "void none(s32 a, s32 b)"),
    ("void play(s32 id, void *where) {", "void play(s32 id, void *where) {\n    play(1, 2, 3);"), ("{", "{ /* c */"),
]


def args(rng):
    if rng.random() < .6:
        src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2))
        callees = mutate(rng, CALLEES, CALLEE_EDITS, rounds=(0, 0, 1, 2))
        name = "tick"
    else:
        src = mutate(rng, PROTO_SRC, EDITS, rounds=(0, 0, 1, 1, 2))
        callees = mutate(rng, PROTO_CALLEES, CALLEE_EDITS, rounds=(0, 0, 1, 2))
        name = "load"
    if rng.random() < .05:
        callees = ""
    if rng.random() < .03:
        name = "nope"
    return [src, name, callees]


FUNCTIONS = {"callee_arity_trim.variants": args}
