"""Generators for byte_swap_helpers (tests/module_diff.py): the loader of tests/test_byte_swap_helpers.py (expanded word and halfword
swaps, shared dividends), mutated so signed words, rewritten words and unrelated arithmetic occur beside the repairable shapes."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate  # noqa: E402

SWAP = '((((({x} & 0xFF) << 8) + ((u32) ({x} & 0xFF00) >> 8)) << 0x10) + ((({t} & 0xFF) << 8) + ({t} >> 8)))'
SWAP2 = '((((({x} & 0xFF) << 8) + (({x} & 0xFF00) >> 8)) << 16) + (((({x} >> 16) & 0xFF) << 8) + ((({x} >> 16) & 0xFF00) >> 8)))'
LOAD = '''void load(u32 *in, s32 *out, u16 *pair) {{
    u32 word;
    u32 high;
    u32 next;
    u32 top;
    u16 half;

    word = in[0];
    high = word >> 0x10;
    out[0] = (s32) {a} / 4;
    next = in[1];
    top = next >> 0x10;
    out[1] = (s32) ((s32) {b} / 4);
    half = pair[0];
    pair[0] = (u16) (((half & 0xFF) << 8) + (half >> 8));
}}
'''
OTHER = '''void f(u16 *p, s32 *out) {
    u16 half;

    half = p[0];
    out[0] = (((half & 0xFF) << 8) + (half >> 8)) - 0x100;
}
'''
DIV = '''void f(u32 a, u32 b, u32 *out) {
    out[0] = (a + 1) / 4;
    out[1] = (b + 1) / 4;
}
'''
DIV2 = '''void f(s32 *a, s32 *out) {
    out[0] = (s32) (a[0]) / 8;
    out[1] = (s32) ((s32) g(a[1]) / 8);
    out[2] = (s32) a[2] / 8;
}
'''
EDITS = [("    u32 word;", "    s32 word;"), ("    out[0] =", "    word = 0;\n    out[0] ="), ("    u16 half;", "    s16 half;"), ("    u16 half;", "    unsigned short half;"),
         ("0x10;", "16;"), ("high", "hi"), ("/ 4;", "/ 8;"), ("(s32) ((s32)", "(s32) (("), ("pair[0] = (u16)", "pair[0] ="), ("half = pair[0];\n", "half = pair[0];\n    half = 1;\n"),
         ("    u32 top;\n", ""), ("    next = in[1];", "    next = in[1];\n    word = next;"), ("0xFF00", "0xFF0"), ("u32 high;", "s32 high;"),
         ("(s32) a[2] / 8", "(s32) a[2] / 4"), ("out[1] = (s32) ((s32)", "out[1] = (u32) ((s32)"), ("volatile", "int"), ("void load", "void load2"),
         ("    u16 half;\n", "    u16 half;\n    volatile int q;\n"), ("(half >> 8)", "(half >> 8) + 1"), ("out[0] = (s32)", "out[0] = (u32)")]


def args(rng):
    kind = rng.random()
    if kind < .6:
        a = rng.choice([SWAP, SWAP2]).format(x="word", t="high")
        b = rng.choice([SWAP, SWAP2]).format(x="next", t="top")
        src, name = LOAD.format(a=a, b=b), "load"
    elif kind < .75:
        src, name = OTHER, "f"
    elif kind < .9:
        src, name = DIV, "f"
    else:
        src, name = DIV2, "f"
    src = mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2))
    return [src, rng.choice([name] * 25 + ["nope"]), ""]


FUNCTIONS = {"byte_swap_helpers.variants": args}
