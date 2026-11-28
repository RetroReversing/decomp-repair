"""Generators for switch_default_join_skip (tests/module_diff.py): an interpreter loop with a `default:` arm and a result test."""
from . import common

BASE = """void tick(Voice *v) {
    s32 result;
    s32 e;
    do {
        switch (next(v)) {
            case 0x1:
                if (v->a) {
                    v->b = 1;
                } else {
                    case 0x0:
                    block_4:
                    goto release;
                }
                result = 0;
                break;
            case 0x2:
                work(v);
            default:
                result = 0;
                break;
            case 0x3:
                result = run(v);
                break;
            case 0x6:
                e = find(v);
                result = 0;
                if (e) {
                    v->c = e;
                } else {
                    goto block_4;
                }
                break;
        }
        goto complete;
        release:
        stop(v);
        result = 1;
        complete:
        if (result & 0xFF)
            break;
    } while (++v->n < 0x21);
}
"""

SWAPS = [
    ("if (result & 0xFF)", ["if (v->stop)", "if ((result) & 0xFF)", "if (result)", "if (res & 0xFF)", "if (result & 0xFF)"]),
    ("default:\n                result = 0;", ["default:\n                result = v->k;", "default:\n                result = 0x10;", "default:\n                result = 0;",
                                               "default:\n                v->z = 0;", "default:\n                result = 07;"]),
    ("work(v);\n            default:", ["work(v);\n            break;\n            default:", "default:", "work(v);\n            default:"]),
    ("goto complete;", ["goto complete;", "goto finish;", "x = 1;"]),
    ("complete:", ["complete:", "finish:", "other:"]),
    ("release:\n        stop(v);\n        result = 1;", ["release:\n        stop(v);\n        result = 1;", "release:\n        result = 1;\n        stop(v);", "release:\n        if (a) { stop(v); }\n        result = 1;"]),
    ("goto block_4;", ["goto block_4;", "goto other_4;"]),
    ("case 0x0:\n                    block_4:\n                    goto release;", ["case 0x0:\n                    block_4:\n                    goto release;", "block_4:\n                    goto release;", "case 0x0:\n                    goto release;"]),
    ("switch (next(v))", ["switch (next(v))", "switch (op)"]),
    ("s32 result;", ["s32 result;", "u8 result;", "unsigned char result;", "int res;"]),
    ("break;\n            case 0x3:", ["break;\n            case 0x3:", "case 0x3:"]),
    ("do {", ["do {", "do {\n        done = 1;", "do {\n        command_test = 2;"]),
]


def source(rng):
    text = BASE
    for old, news in SWAPS:
        if rng.random() < .35 and old in text:
            text = text.replace(old, rng.choice(news), 1)
    if rng.random() < .08:
        text = text.replace("\n        goto complete;", "\n" * rng.choice([1, 40, 120]) + "        goto complete;" if False else "\n        goto complete;")
    if rng.random() < .1:
        text = text.replace("        goto complete;", "        // " + "x" * 1300 + "\n        goto complete;", 1)
    if rng.random() < .08:
        text = text.replace("switch (next(v)) {", "switch (next(v)) { switch (z) {}", 1) if rng.random() < .5 else text.replace("do {", "do { switch (q) { case 1: break; }", 1)
    if rng.random() < .05:
        text = text.replace("    s32 e;", "    s32 e;\n" + common.c_text(rng, 4), 1)
    if rng.random() < .1:
        text = text.replace("    ", "\t")
    return text


def variants(rng):
    return [source(rng), rng.choice(["tick"] * 19 + ["tock"])]


FUNCTIONS = {"switch_default_join_skip.variants": variants}
