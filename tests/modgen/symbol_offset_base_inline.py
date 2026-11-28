"""Generators for symbol_offset_base_inline: a base pointer from a symbol, read as P[N] in a loop (the module's test shape, mutated)."""
SOURCE = '''typedef unsigned char u8;
typedef unsigned int u32;
typedef int s32;
extern s32 gMode;
extern u8 gMask;
extern void draw(u32);

void frame(void)
{
    s32 *mode;
    u8 *flags;
    u32 i;
    u32 mask;
    mode = &gMode;
    flags = ((u8 *) mode) - 0x21;
    i = 0;
    do
    {
        mask = 1U << i;
        if (flags[0] & mask)
        {
            draw(i);
        }
        if (flags[-1] & mask)
        {
            draw(mask);
        }
        i += 1;
    }
    while (i < 6);
}
'''


def args(rng):
    s = SOURCE
    ty = rng.choice(["u8", "u8", "u32", "s32", "unsigned char", "f32"])
    s = s.replace("u8 *flags", f"{ty} *flags").replace("((u8 *) mode)", f"(({ty} *) mode)")
    if rng.random() < .3:
        s = s.replace("flags = ((u8 *) mode)", "flags = ((u8 *) &gMode)") if rng.random() < .5 else s.replace("flags = ((", "flags = (")
    if rng.random() < .3:
        s = s.replace("- 0x21", rng.choice(["+ 0x10", "- 33", "+ 16", "-0x1", "+ 010"]))
    if rng.random() < .3:
        s = s.replace("flags[0]", rng.choice(["flags[0x2]", "flags[ 3 ]", "flags[- 1]", "flags [4]"]))
    mut = rng.random()
    if mut < .08:
        s = s.replace("draw(mask);", "draw(*flags);")
    elif mut < .16:
        s = s.replace("i = 0;", "i = 0; flags = flags;")
    elif mut < .22:
        s = s.replace("mode = &gMode;", "mode = &gMode; mode = mode + 1;")
    elif mut < .28:
        s = s.replace("u32 mask;", "volatile u32 mask;")
    elif mut < .34:
        s = s.replace("    u8 *flags;\n", "    u8 *flags; u8 *other;\n    other = ((u8 *) mode) + 4;\n    ")
    elif mut < .4:
        s = s.replace("    flags = ", "    gMask = 1; flags = ")
    if rng.random() < .05:
        s = s.replace("frame", "other", 1)
    return [s, rng.choice(["frame"] * 19 + ["nope"])]


FUNCTIONS = {"symbol_offset_base_inline.variants": args}
