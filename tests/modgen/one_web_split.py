"""Generators for one_web_split: local_web_split's scratch-local functions, with three or more webs of one local."""
from . import common
from .local_web_split import BASES, EDITS

THREE = '''void f(s32 a, s32 *out) {
    s32 v;

    v = 1;
    out[0] = v;
    if (a == 1) {
        v = 2;
        out[1] = v;
    }
    if (a == 2) {
        v = 3;
        out[2] = v;
    }
    if (a == 3) {
        v = 4;
        out[3] = v;
    }
}
'''
FOUR = THREE.replace("    if (a == 3) {", "    if (a == 4) {\n        v = 5;\n        out[4] = v;\n    }\n    if (a == 3) {")
MORE = [(THREE, "f"), (THREE, "f"), (FOUR, "f"), (FOUR, "f")]


def args(rng):
    base, name = rng.choice(MORE + BASES)
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .05:
        name = "missing"
    return [src, name]


FUNCTIONS = {"one_web_split.variants": args}
