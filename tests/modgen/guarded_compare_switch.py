"""Generators for guarded_compare_switch (tests/module_diff.py): a compare tree whose leaves compute `x = y & K;` before an early-return guard."""
from . import common

SOURCE = '''
typedef int s32;
void f(s32 v, s32 input) {
    s32 copy;
    if (v != 16) {
        if (v < 17) {
            if (v != 7) {
                s32 local;
                local = input & 255;
                if (v != 10) { return; }
                use(local);
            } else { use(7); }
        } else if (v == 64) { use(64); }
        else {
            copy = input & 255;
            if (v != 91) { return; }
            use(copy);
        }
    } else { use(16); }
}
'''
EDITS = [("s32 copy;", "static s32 copy;"), ("s32 input)", "volatile s32 input)"), ("copy = input & 255;", "global = input & 255;"),
         ("copy = input & 255;", "copy = read() & 255;"), ("if (v != 91) { return; }", "if (v < 91) { return; }"), ("91", "0x5b"), ("v != 10", "v != 0x0a"),
         ("v != 7", "v != 8"), ("v == 64", "v == 63"), ("v == 64", "v != 64"), ("local = input & 255;", "local = input & 0xff;"), ("& 255", "& 15"),
         ("s32 copy;", "int copy;"), ("s32 copy;", ""), ("s32 local;\n", ""), ("s32 local;", "s32 other;"), ("use(7);", "use(7); break;"),
         ("if (v != 16)", "if (v != 16 + 0)"), ("v < 17", "v < 20"), ("{ return; }", "{ return; break; }"), ("use(16);", "return;"), ("s32 v", "unsigned v"),
         ("typedef int s32;", "typedef volatile int s32;"), ("local = input & 255;", "local = copy & 255;"), ("copy = input & 255;", "copy = copy & 255;"),
         ("v != 91", "v != 010"), ("v != 10", "v != 99999999999999999999999999999999999999999999")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"guarded_compare_switch.variants": args}
