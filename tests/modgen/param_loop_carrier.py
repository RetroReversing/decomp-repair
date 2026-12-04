"""Generators for param_loop_carrier (tests/module_diff.py): the voice-chain walk of the module's tests, with edits."""
from modgen.common import mutate

GOTO = 's32 walk(u32 id) {\n    s32 ret = -1;\n    s32 head;\n    s32 slot;\n    s32 next;\n    s32 byte;\n    Node *node;\n    Node *found;\n    u32 key;\n    if (id == -1U) {\n        goto __repair_default_head;\n    }\n    {\n        node = first;\n        if (node != NULL) {\n            for (;;) {\n                key = node->key;\n                if (key == id) {\n                    found = node;\n                } else {\n                    found = NULL;\n                    if (id >= key) {\n                        node = node->link;\n                        if (node != NULL) {\n                            continue;\n                        }\n                    }\n                }\n                break;\n            }\n        }\n    }\n    if (found != NULL) {\n        head = found->head;\n    } else {\n__repair_default_head:\n        head = -1;\n    }\n    while (head != -1) {\n        slot = (head & 0xFF) * 0x1A0;\n        next = *(s32 *)(table + slot);\n        if (*(s32 *)(check + slot) == head) {\n            use(table + slot);\n            head = *(u8 *)(table + slot + 0x63);\n            last[head * 4] = 1;\n            count = head;\n            ret = 0;\n        }\n        head = next;\n    }\n    return ret;\n}\n'

SIMPLE = '''void f(s32 n, s32 *out) {
    s32 acc;
    s32 i;
    u32 raw;
    acc = n + 1;
    i = 0;
    while (i < 4) {
        raw = out[i];
        out[i] = raw + acc;
        raw = out[i + 1];
        out[i + 2] = raw;
        i = i + 1;
    }
    raw = 5;
    out[0] = raw;
}
'''

EDITS = [("        head = next;\n", "        head = next + id;\n"), ("slot = (head & 0xFF) * 0x1A0;", "slot = (head & 0xFF) * 0x1A0 + id;"),
         ("            ret = 0;\n        }\n", "            ret = 0;\n        }\n        count = head;\n"), ("use(table + slot);", "use(&id);"),
         ("    while (head != -1) {", "again:\n    while (head != -1) {"), ("    return ret;", "    if (ret) goto again;\n    return ret;"),
         ("s32 head;", "u32 head;"), ("s32 head;", "unsigned int head;"), ("u32 id", "s32 id"), ("u32 id", "int id"), ("u32 id", "u32 id, s32 other"),
         ("head = *(u8", "head += *(u8"), ("count = head;", "count = head++;"), ("            ret = 0;", "            ret = 0;\n            break;"),
         ("last[head * 4] = 1;", "last[head * 4] = 1; head->x = 2;"), ("    s32 ret = -1;\n", ""), ("s32 slot;", "volatile s32 slot;"),
         ("s32 next;", "s32 next, extra;"), ("    while (head != -1) {", "    for (;;) {"), ("        head = next;\n    }", "        head = next;\n    } while (0);"),
         ("walk", "talk"), ("head = -1;\n    }", "head = -1;\n    }\n    head = 3;"), ("count = head;", "count = id;"),
         ("        slot = (head", "        id = 1;\n        slot = (head"), ("last[head * 4] = 1;", "last[head * 4] = 1;\n            head = 4;")]
SEDITS = [("raw = 5;", "raw = raw + 1;"), ("raw = out[i + 1];", "raw += out[i + 1];"), ("    while (i < 4) {", "    do {"), ("        i = i + 1;\n    }", "        i = i + 1;\n    } while (i < 4);"),
          ("u32 raw;", "s32 raw;"), ("s32 n", "u32 n"), ("raw = out[i];", "raw = out[i]; if (n) goto top;"), ("    acc = n + 1;", "top:\n    acc = n + 1;"),
          ("        out[i] = raw + acc;\n", "        out[i] = raw + acc;\n        raw++;\n"), ("raw = out[i + 1];", "raw = raw + out[i + 1];"),
          ("    raw = 5;", "    raw = 5; raw -= 1;"), ("    acc = n + 1;", "    acc = n + 1;\n    n = acc;"), ("out[0] = raw;", "out[0] = raw + n;"),
          ("while (i < 4)", "for (; i < 4; )"), ("    i = 0;\n", "    i = 0;\n    raw = 2;\n")]


def args(rng):
    if rng.random() < .75:
        src, name = mutate(rng, GOTO, EDITS, (0, 0, 1, 1, 2)), "walk"
    else:
        src, name = mutate(rng, SIMPLE, SEDITS, (0, 1, 1, 2)), "f"
    return [src, name if rng.random() < .96 else "nope"]


FUNCTIONS = {"param_loop_carrier.variants": args}
