"""Generators for byte_mask_local (tests/module_diff.py): a word local assigned only a byte-masked value."""
from modgen.common import mutate

SOURCE = '''void f(int x) {
    s32 channel;
    channel = (x & 0xFF);
    use(channel * 16);
    if (x == channel) use(x);
}
'''

EDITS = [("use(channel * 16);", "channel++;"), ("use(channel * 16);", "use(&channel);"), ("use(channel * 16);", "use(sizeof(channel));"),
         ("use(channel * 16);", "use(channel);"), ("0xFF", "0x1FF"), ("0xFF", "255"), ("0xFF", "0xff"), ("0xFF", "255u"),
         ("use(channel * 16);", "{ int channel; use(channel); }"), ("channel * 16", "channel * 016"), ("channel * 16", "channel * 0x7fffff"),
         ("channel * 16", "channel * 0x800000"), ("channel * 16", "channel * 000"), ("channel * 16", "channel * 99999999999999999999999999999"),
         ("s32 channel;", "int channel;"), ("s32 channel;", "u32 channel;"), ("s32 channel;", "s32 channel;\n    s32 other;"), ("s32 channel;", "volatile s32 channel;"),
         ("    channel = (x & 0xFF);\n", "    channel = (x & 0xFF);\n    channel = x & 0xFF;\n"), ("channel = (x & 0xFF);", "channel = x & 0xFF;"),
         ("channel = (x & 0xFF);", "channel = x;"), ("channel = (x & 0xFF);", "channel += x & 0xFF;"), ("if (x == channel)", "if (channel == x)"),
         ("if (x == channel)", "if (x != channel)"), ("    use(channel * 16);", "    {\n    s32 channel;\n    }\n    use(channel * 16);"),
         ("void f(", "void g("), ("    if (x", "    s32 *channel2 = 0;\n    if (x"), ("use(x);", "use(x * channel);")]
HEADERS = ["", "", "", "#define u8 volatile char", "typedef volatile char u8;", "#define channel 3", "#undef channel"]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["f"] * 20 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"byte_mask_local.variants": args}
