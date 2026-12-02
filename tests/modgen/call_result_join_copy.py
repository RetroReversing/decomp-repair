"""Generators for call_result_join_copy (tests/module_diff.py): a call's pointer result stored, then used after a join."""
from .common import mutate

SOURCE = '''typedef struct { u8 pad[16]; u32 color; } Item;
Item *make(s32, s32);
void show(void *, s32, Item *);
extern Item *gCurrent;
extern u16 gPhase;
extern u32 gTable[];
extern u8 gShow;

void draw(void *list, s32 mode) {
    Item *item;
    u32 phase;
    u32 *color;
    item = make(mode, 0);
    gCurrent = item;
    phase = gPhase & 63;
    if (phase >= 32) {
        phase = 63 - phase;
    }
    if (mode & 1) {
        color = gTable + 1;
    } else {
        color = gTable + 9;
    }
    item->color = *color & ~255;
    if (gShow) {
        show(list, 1, item);
    }
}
'''

EDITS = [
    ("void show(void *, s32, Item *);", "void show();"), ("void show(void *, s32, Item *);", "void show(void *, s32);"),
    ("void show(void *, s32, Item *);", ""), ("    gCurrent = item;\n", ""), ("    gCurrent = item;\n", "    gCurrent = item;\n    keep(item);\n"),
    ("    if (gShow) {", "    while (gShow--) {"), ("item = make(mode, 0);", "item = make(mode, 0);\n    item = make(mode, 1);"),
    ("    item->color = *color & ~255;\n", "    item->color = *color & ~255;\n    keep(item);\n"),
    ("        show(list, 1, item);", "        show(list, 1, item);\n        show(list, 2, item);"),
    ("    Item *item;\n", ""), ("void draw(void *list, s32 mode)", "void draw(Item *item, s32 mode)"),
    ("    Item *item;\n", "    struct Item *item;\n"), ("        show(list, 1, item);\n    }\n}", "        show(list, 1, item);\n    }\n    keep(item);\n}"),
    ("    if (mode & 1) {", "    if (mode & 1) {\n        item->color = 1;"), ("show(list, 1, item)", "show(list, item_copy, item)"),
    ("    u32 phase;\n", "    u32 phase;\n    Item *other;\n"), ("item = make(mode, 0);", "if (mode) {\n    item = make(mode, 0);"),
    ("    if (phase >= 32) {", "    switch (phase) {"), ("(void *, s32, Item *)", "(void *, Item *, Item *)"),
    ("    item->color = *color & ~255;\n    if (gShow) {\n        show(list, 1, item);\n    }\n", "    item->color = 1;\n    item->pad[0] = 2;\n"),
]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, rng.choice(["draw"] * 20 + ["nope"])]


FUNCTIONS = {"call_result_join_copy.variants": args}
