"""Generators for global_element_load_stage: the module test's flip function, edited (types, plain statements, calls, writes, header)."""
from . import common

K = common.test_constants("global_element_load_stage")
SOURCE = K["SOURCE"]
BIG = '''extern s32 gWords[];
extern f32 gScale;
void flip(Thing *thing, s32 *out)
{
    s32 a;

    a = out[0];
    thing->velX = -thing->velX;
    out[1] = a;
    thing->velY = -thing->velY;
    if (a) {
        thing->flag = 1;
        thing->w = gWords[0x10];
        thing->scale = gScale;
    }
    *out = gWords[2];
}
'''
EDITS = [
    ("extern u8 gTags[];", "extern u16 gTags[];"), ("extern u8 gTags[];", "extern volatile u8 gTags[];"), ("extern u8 gTags[];", "extern struct T gTags[];"),
    ("extern u8 gTags[];", "extern u8 gTags;"), ("gTags[3]", "gTags"), ("gTags[3]", "gTags[0x3]"), ("gTags[3]", "gTags[i]"), ("gTags[3]", "gTags[3] + 1"),
    ("    thing->state", "    ping();\n    thing->state"), ("    thing->state", "    gTags[3] = 0;\n    thing->state"), ("    thing->state", "    thing->aux = 1;\n    thing->state"),
    ("thing->state", "*thing"), ("thing->state", "state"), ("thing->state", "thing.state"), ("{\n    thing->velX", "{\n    u8 t;\n\n    thing->velX"),
    ("    thing->velX = -thing->velX;\n", "    asm(\"nop\");\n"), ("    thing->velX = -thing->velX;\n", "    volatile int x;\n"), ("apply(thing);", "if (thing) {\n        thing->s2 = gTags[1];\n    }"),
    ("flip", "flop"), ("\n    apply", "\n    thing->a = 1;\n    thing->b = gTags[2];\n    apply"), ("thing->velY", "gTags[3]"), ("temp_copy", "x"), ("{\n", "{\n    s32 temp_copy;\n"),
    ("    thing->velX = -thing->velX;\n", "  thing->velX = 1; thing->velY = 2;\n"), ("    thing->velX = -thing->velX;\n", "#if 1\n    thing->velX = 1;\n#endif\n"),
]
HEADERS = ["", "", "extern u8 gTags[];\n", "extern s16 gTags[];\n", "extern u8 gTags;\n"]


def args(rng):
    base, name = rng.choice([(SOURCE, "flip"), (SOURCE, "flip"), (BIG, "flip")])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    header = rng.choice(HEADERS)
    if header and rng.random() < .7:
        src = src.replace("extern u8 gTags[];\n", "")
    if rng.random() < .05:
        name = "missing"
    return [src, name, header]


FUNCTIONS = {"global_element_load_stage.variants": args}
