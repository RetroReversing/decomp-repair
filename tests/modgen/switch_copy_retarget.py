"""Generators for switch_copy_retarget (tests/module_diff.py): a byte copy `copy = original;` read in one case of a later switch."""
from modgen.common import mutate

SOURCE = '''void f(u8 arg0) {
    u8 original;
    u8 copy;
    original = arg0;
    copy = original;
    switch (arg0) {
    case 1:
        use(copy);
        break;
    case 2:
        use(original);
        break;
    case 3:
        use(original);
        return;
    }
}
'''
EDITS = [("    u8 copy;\n", "    unsigned char copy;\n"), ("    u8 copy;\n", "    s32 copy;\n"), ("    u8 original;\n", "    unsigned char original;\n"), ("    u8 copy;\n", "    u8 copy;\n    u8 copy;\n"),
         ("    u8 original;\n", "    u8 original = 1;\n"), ("        use(copy);", "        use(copy); use(copy);"), ("        use(copy);", "        use(&copy);"), ("        use(copy);", "        copy++;"),
         ("        use(original);\n        break;", "        original = 1;\n        break;"), ("        use(original);\n        return;", "        use(original);"),
         ("        break;\n    case 2", "    case 2"), ("        break;\n    case 2", "        return;\n    case 2"), ("        break;\n    case 2", "        return 1;\n    case 2"),
         ("    case 2:\n        use(original);\n        break;\n", "    case 2:\n"), ("    case 3:\n        use(original);", "    case 3:\n        use(copy);"),
         ("    case 3:", "    default:"), ("    case 3:", "    case 3: {"), ("    switch (arg0) {", "    original = 2;\n    switch (arg0) {"),
         ("    switch (arg0) {", "    while (1) {\n    switch (arg0) {"), ("    copy = original;\n", "    copy = original;\n    use(original);\n"), ("    copy = original;\n", "    copy = arg0;\n"),
         ("    copy = original;\n", "    copy = copy;\n"), ("    copy = original;\n", "    if (arg0) copy = original;\n"), ("    copy = original;\n", "    copy = original; copy += 1;\n"),
         ("    original = arg0;\n", "    original = arg0;\n    use(&original);\n"), ("void f", "void g"), ("    }\n}", "    }\n    use(copy);\n}"), ("    }\n}", "    }\n    switch (original) { case 1: use(copy); break; }\n}"),
         ("    u8 copy;\n", "    u8 copy, other;\n"), ("        use(original);\n        break;", "        use(original); goto out;"), ("        break;\n    case 3", "        break;\n    case 3:\n        use(original);\n        break;\n    case 4"),
         ("    case 1:", "    case 1:\n    case 0:")]
HEADERS = ["", "", "", "", "#define u8 unsigned char", "#undef copy", "#define original arg0", "typedef volatile unsigned char u8;"]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2, 3)), rng.choice(["f"] * 20 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"switch_copy_retarget.variants": args}
