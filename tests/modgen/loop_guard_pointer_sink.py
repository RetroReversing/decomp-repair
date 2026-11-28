"""Generators for loop_guard_pointer_sink (tests/module_diff.py): the cheat-code checker shape, mutated."""

BASE = '''void check(Input *in) {
    Cheat *c;
    s32 found;
    s32 *key;

    key = &D_801070A0;
    if (D_801070A0 != 0) {
        found = 0;
        for (c = D_800AA388; c->codes != NULL; c++) {
            if (c->active != 0) {
                if (*key != c->codes[in->pos]) {
                    c->active = 0;
                } else {
                    found = 1;
                }
            }
        }
        if (found) {
            in->pos++;
        }
    }
}
'''

MUT = [
    lambda s: s.replace('            in->pos++;', '            in->pos += *key;'),
    lambda s: s.replace('    if (D_801070A0 != 0) {', '    if (*key != 0) {'),
    lambda s: s.replace('                    found = 1;', '                    found = 1;\n                    continue;'),
    lambda s: s.replace('c->codes != NULL; c++', 'next(c) != NULL; c++'),
    lambda s: s.replace('c = D_800AA388; ', ''),
    lambda s: s.replace('; c++)', '; )'),
    lambda s: s.replace('key = &D_801070A0;', 'key = D_801070A0;'),
    lambda s: s.replace('key = &D_801070A0;', 'key = & D_801070A0;'),
    lambda s: s.replace('key = &D_801070A0;', 'key = key;'),
    lambda s: s.replace('key = &D_801070A0;', 'key = &key;'),
    lambda s: s.replace('for (c', 'for(c'),
    lambda s: s.replace('c++) {', 'c++)\n        {'),
    lambda s: s.replace('c++) {', 'c++)\n        x = 1;\n        {'),
    lambda s: s.replace('c->codes != NULL', 'c->codes != 0 && c->n < 3'),
    lambda s: s.replace('c++) {', 'c += 1) {'),
    lambda s: s.replace('        found = 0;', '        found = 0;\n        z = *key;'),
    lambda s: s.replace('    }\n}\n', '        z = *key;\n    }\n}\n'),
    lambda s: s.replace('    }\n}\n', '    }\n    z = *key;\n}\n'),
    lambda s: s.replace('\n    if (D_80', '\n    /* for (;;) */\n    if (D_80'),
    lambda s: s.replace('        for (c', '        for (c', 1).replace('            if (c->active', '            // key\n            if (c->active'),
    lambda s: s.replace('    key = &D_801070A0;\n', '    key = &D_801070A0;\n    key2 = &D_801070A8;\n').replace('s32 *key;', 's32 *key;\n    s32 *key2;').replace('if (*key !=', 'if (*key2 !='),
    lambda s: s.replace('        }\n        if (found)', '        }\n        for (c = D_800AA388; c->codes != NULL; c++) {\n            z = *key;\n        }\n        if (found)'),
    lambda s: s.replace('    key = &D_801070A0;\n    if', '    if'),
    lambda s: s.replace('    key = &D_801070A0;\n    if (D_801070A0 != 0) {', '    if (D_801070A0 != 0) {\n        key = &D_801070A0;'),
    lambda s: s.replace('\n', '\r\n'),
    lambda s: s.rstrip('\n'),
    lambda s: s.replace('    }\n}\n', '    }'),
    lambda s: s.replace('\t', ' ').replace('    ', '\t'),
    lambda s: s.replace('for (c = D_800AA388; c->codes != NULL; c++)', 'for (c = D_800AA388; c->codes != NULL; c++, found++)'),
    lambda s: s.replace('for (c = D_800AA388; c->codes != NULL; c++)', 'for (c = D_800AA388, d = 1; c->codes != NULL; c++)'),
]


def args(rng):
    s = BASE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        s = rng.choice(MUT)(s)
    return [s, rng.choice(["check"] * 12 + ["other"])]


FUNCTIONS = {"loop_guard_pointer_sink.variants": args}
