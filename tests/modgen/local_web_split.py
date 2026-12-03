"""Generators for local_web_split: the module tests' scratch-local functions (arms, goto labels, loops, a switch with a goto exit, a self-reading
chain), edited."""
import ast
from pathlib import Path

from . import common

_tree = ast.parse((Path(__file__).resolve().parent.parent / "test_local_web_split.py").read_text())
SOURCES = {}
for _node in _tree.body:
    if isinstance(_node, ast.Assign) and isinstance(_node.value, ast.Constant) and isinstance(_node.value.value, str):
        SOURCES[_node.targets[0].id] = _node.value.value
ARMS, POINTER_LOOP, GOTO_EXIT = SOURCES["ARMS"], SOURCES["POINTER_LOOP"], SOURCES["GOTO_EXIT"]
INNER = '''void f(s32 a, s32 *out) {
    s32 v;

    v = 1;
    if (a) {
        v = 2;
    }
    out[0] = v;
    if (a == 3) {
        v = 9;
        out[1] = v;
    }
}
'''
RETURNS = '''void f(s32 a, s32 *out) {
    s32 v;

    v = a & 7;
    if (v == 1) {
        v = 0x10;
        out[0] = v;
        return;
    }
    out[1] = v;
}
'''
LOOP = '''void f(s32 a, s32 *out) {
    s32 v;

    v = 1;
    while (a--) {
        out[0] = v;
        if (a == 5) {
            v = 2;
        }
    }
    v = 3;
    out[1] = v;
}
'''
CHAIN = '''void f(Entry *entry, s32 count) {
    u32 size;

    if (count != 0) {
        size = count * 0x28;
        load(entry, size);
    }
    if (entry != 0) {
        size = entry->size;
        size = swap(size);
        size = round_up(size);
        load(entry, size);
    }
}
'''
LABELS = '''void f(s32 a, s32 *out) {
    s32 v;

    if (a == 1) {
        v = 1;
top:
        out[0] = v;
        if (out[1]) goto top;
        return;
    }
    if (a == 2) {
        v = 2;
        out[2] = v;
        return;
    }
    if (a == 3) {
        v = 3;
        out[3] = v;
    }
}
'''
SWITCH = '''void f(s32 mode, s32 *out) {
    s32 t;

    switch (mode) {
    case 1:
        t = out[0];
        out[1] = t;
        break;
    case 2:
        t = out[2];
        out[3] = t + 1;
        break;
    default:
        t = 5;
        out[4] = t;
        break;
    }
}
'''
BASES = [(ARMS, "f"), (POINTER_LOOP, "f"), (GOTO_EXIT, "h"), (INNER, "f"), (RETURNS, "f"), (LOOP, "f"), (CHAIN, "f"), (LABELS, "f"), (SWITCH, "f")]
EDITS = [
    ("D_cursor = packet + 2;", "keep(&packet); D_cursor = packet + 2;"), ("    if (mode == 1) {", "    D_out = first;\n    if (mode == 1) {"), ("register u32 second;", "u32 second;"),
    ("register ", "volatile "), ("s32 *packet;", "s32 *packet = 0;"), ("s32 *packet;", "s32 packet[2];"), ("packet[0] = 0;", "{ s32 *packet; packet = 0; }"),
    ("    done(rec);", "    done(rec, scratch);"), ("goto exit;", "goto exit2;"), ("exit:", "exit2:"), ("return;\n    }\n    out[1] = v;", "}\n    out[1] = v;"),
    ("v = 2;", "v += 2;"), ("v = 3;", "v = v + 3;"), ("size = swap(size);", "size = 3;"), ("size = round_up(size);", "size = size + 1;"), ("while (a--)", "for (;;)"),
    ("}\n    v = 3;", "}\n    v = 3;\n    out[2] = v;"), ("out[0] = v;\n        if (a == 5)", "if (a == 5)"), ("o = other[i];", "o = other[i] + 1;"), ("            o = other[i];\n            if (o == 0) {\n                continue;\n            }",
                                                                                            "            if (o == 0) {\n                continue;\n            }\n            o = other[i];"),
    ("    }\n}\n", "    }\n    out[2] = *(s32 *) o;\n}\n"), ("void f", "void g"), ("{\n", "{\n    int unused;\n"), ("=", "= (1) +"), ("t = 5;", "t = (t);"), ("break;\n    default", "goto fin;\n    default"),
    ("        t = out[2];", "        t = out[2];\nlab:"), ("case 2:", "case 2: case 3:"), ("out[1] = t;", "out[1] = t; out[9] = t;"), ("v = 1;", "v = 1; v = 2;"),
    ("s32 v;", "s32 v, w;"), ("s32 v;", "register s32 v;"), ("&", "& "), ("    s32 v;\n", "    s32 v;\n    s32 v2;\n"),
]


def args(rng):
    base, name = rng.choice(BASES)
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .05:
        name = "missing"
    return [src, name]


FUNCTIONS = {"local_web_split.variants": args}
