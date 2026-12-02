"""Generators for rmw_read_fence (tests/module_diff.py): a may-alias store through a pointer followed by a global's increment."""
from modgen.common import mutate

SOURCE = '''typedef struct { u8 pad[16]; u32 color; } Item;
extern u16 gTick;
extern u16 gAlpha;

void pulse(Item *current) {
    u32 m;
    u32 packed;
    m = current->color & (~255);
    packed = m | (gAlpha << 3);
    *((volatile u32 *) (&current->color)) = packed;
    gTick++;
}
'''

EDITS = [("gTick++;", "gTick += 2;"), ("gTick++;", "gTick += 0x10u;"), ("gTick++;", "gTick = gTick + 1;"), ("gTick++;", "gTick = gTick + 3;"),
         ("gTick++;", "gTick = gAlpha + 1;"), ("extern u16 gTick;\n", ""), ("extern u16 gTick;", "extern u16 *gTick;"), ("extern u16 gTick;", "extern volatile u16 gTick;"),
         ("extern u16 gTick;", "extern unsigned short gTick;"), ("extern u16 gTick;", "extern u16 gTick[4];"), ("*((volatile u32 *) (&current->color)) = packed;", "current->color = packed;"),
         ("= packed;", "= packed + gTick;"), ("*((volatile u32 *) (&current->color)) = packed;", "*(u32 *) &current->color = packed;"),
         ("*((volatile u32 *) (&current->color)) = packed;", "*current = packed;"), ("*((volatile u32 *) (&current->color)) = packed;", "*p == packed;"),
         ("    gTick++;\n", "    gTick++;\n    gTick++;\n"), ("    gTick++;\n", "    gTick++;\n    gTick();\n"), ("    u32 m;", "    u32 m;\n    u16 rmw_c;"),
         ("    u32 m;", "    u32 m;\n    u16 rmw_c, rmw_c_;"), ("    m = ", "    while (m) { }\n    m = "), ("    m = ", "#if 1\n    m = "), ("    m = ", "    for (;;) {}\n    m = "),
         ("    gTick++;", "  \tgTick++;"), ("void pulse(", "void other(")]
HEADERS = ["", "", "", "extern s32 gTick;\n", "extern volatile u8 gTick;", "extern u8 gTick;\nextern u8 gAlpha;"]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["pulse"] * 20 + ["other"]), rng.choice(HEADERS)]


FUNCTIONS = {"rmw_read_fence.variants": args}
