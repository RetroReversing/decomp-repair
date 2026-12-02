"""Generators for volatile_pointer_reread (tests/module_diff.py): the module's own track-marker state machine (a volatile global
pointer read through casts, with `marker = G;` before and a store through the local), mutated so reads fold, assign, or are left alone."""
from . import common

SOURCE = '''typedef float f32;
typedef struct { char pad[0x12C]; f32 field_12C; } Marker;
extern void *volatile gMarker;
#define MARKER (*(void **) &gMarker)
extern void tick(void);

void step(int mode)
{
    Marker *marker;
    f32 temp;
    switch (mode) {
    case 1:
        marker = MARKER;
        marker->field_12C = (f32) (marker->field_12C - 0.5f);
        temp = ((Marker *) (gMarker))->field_12C;
        if (temp < 0.0f) {
            marker->field_12C = 0.0f;
            tick();
        }
        break;
    case 2:
        marker = gMarker;
        do {
            if (((temp = ((Marker *) (gMarker))->field_12C) <= 0.0f) || (temp >= 1.0f)) {
                marker->field_12C = 1.0f;
            }
        } while (0);
        break;
    }
}
'''

EDITS = [("extern void *volatile gMarker;", "extern void *gMarker;"), ("            marker->field_12C = 0.0f;\n", "            tick();\n"),
         ("                marker->field_12C = 1.0f;\n", "                tick();\n"),
         ("        marker = gMarker;\n        do", "        marker = gMarker;\n        marker = MARKER;\n        do"),
         ("        break;\n    }\n}", "        break;\n    }\n    for (; ((Marker *) (gMarker))->field_12C < 1.0f;) {\n        marker->field_12C = 1.0f;\n    }\n}"),
         ("((Marker *) (gMarker))", "((Marker *) gMarker)"), ("    Marker *marker;\n", "    Marker *marker = 0;\n"), ("    Marker *marker;\n", "    struct Marker *marker;\n"),
         ("    Marker *marker;\n", ""), ("temp = ((Marker *) (gMarker))->field_12C;", "while (((Marker *) (gMarker))->field_12C) tick();"),
         ("        marker = MARKER;\n", "        marker = MARKER; tick(&marker);\n"), ("        marker = MARKER;\n", "        marker = MARKER; marker = marker + 1;\n"),
         ("temp = ((Marker *) (gMarker))->field_12C;", "marker = ((Marker *) (gMarker))->next;"), ("    f32 temp;\n", "    f32 temp;\n    Marker *m2;\n"),
         ("extern void *volatile gMarker;", "extern void *volatile gMarker[4];"), ("case 2:\n        marker = gMarker;", "case 2:\n        marker = gMarker; {"),
         ("        } while (0);", "        } while (0); }"), ("extern void tick(void);", "extern void tick(void);\nextern Marker *volatile gOther;"),
         ("((Marker *) (gMarker))->field_12C <= 0.0f", "((Marker *) (gMarker))->field_12C <= 0.0f ? ((Marker *) (gMarker))->field_12C : 1")]


def variants(rng):
    src = SOURCE if rng.random() < .97 else common.c_text(rng, 10)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    header = rng.choice(["", "", "extern void *volatile gMarker;\n", "extern Marker *volatile gOther;\n", "/* extern void *volatile gMarker; */"])
    return [src, "step" if rng.random() < .97 else "other", header]


FUNCTIONS = {"volatile_pointer_reread.variants": variants}
