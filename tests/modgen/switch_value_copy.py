"""Generators for switch_value_copy (tests/module_diff.py): a byte local set before a plain switch and read repeatedly in one arm."""
from modgen.common import mutate

SOURCE = '''void f(u8 arg0) {
    u8 key;
    s32 other;
    key = arg0;
    other = key;
    switch (arg0) {
    case 1:
        use(key);
        use(key);
        break;
    case 2:
        use(other);
        return;
    case 3:
        use(key);
        break;
    }
    use(key);
}
'''
EDITS = [("    u8 key;\n", "    unsigned char key;\n"), ("    u8 key;\n", "    s32 key;\n"), ("    u8 key;\n", "    u8 key, key2;\n"), ("    u8 key;\n", "    u8 key;\n    u8 key;\n"),
         ("    key = arg0;\n", "    key = arg0 + key;\n"), ("    key = arg0;\n", "    if (arg0) key = arg0;\n"), ("    key = arg0;\n", ""), ("    key = arg0;\n", "    key = arg0;\n    key += 1;\n"),
         ("    other = key;\n", ""), ("    other = key;\n", "    other = key2;\n"), ("    other = key;\n", "    other += key;\n"), ("        use(key);\n        use(key);", "        use(key);"),
         ("        use(key);\n        use(key);", "        use(key);\n        key = 3;\n        use(key);"), ("        use(key);\n        use(key);", "        use(&key);\n        use(key);"),
         ("        break;\n    case 2", "    case 2"), ("        return;\n    case 3", "    case 3"), ("        return;\n    case 3", "        break;\n    case 3"),
         ("    use(key);\n}", "}"), ("    use(key);\n}", "    use(key);\n    while (1) {}\n}"), ("    switch (arg0) {", "    for (;;) switch (arg0) {"), ("    switch (arg0) {", "    key = 2;\n    switch (arg0) {"),
         ("    case 3:", "    default:"), ("    case 3:", "    foo:"), ("    case 2:", "    case 2: {"), ("void f", "void g"), ("    key = arg0;\n", "    use(key);\n    key = arg0;\n"),
         ("    case 3:\n        use(key);", "    case 3:\n        use(key);\n        use(key);\n        use(key);"), ("    }\n    use(key);", "    }\n    switch (key) { case 1: use(key); use(key); break; case 2: break; }\n    use(key);"),
         ("    case 1:\n", "    case 1:\n    case 0:\n"), ("    u8 key;\n", "    u8 key_copy;\n    u8 key;\n")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"switch_value_copy.variants": args}
