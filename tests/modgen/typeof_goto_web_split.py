"""Generators for typeof_goto_web_split (tests/module_diff.py): the module's test source (a `__typeof__(*table + 0)` local assigned in
two goto-connected blocks) mutated so the split fires and the guards (headers, flags, shadows, escapes, reads) decline."""
from . import common

SOURCE = common.test_constants("typeof_goto_web_split")["SOURCE"]
EDITS = [
    ("        use(index);\n        goto done;", "        use(index);\n        if (c) goto done;\n        use(index);\n        goto done;"),
    ("    index = table[1];", "    index = table[1];\n    if (c > 2) goto done;"),
    ("    use(index);\ndone:", "done:\n    use(index);"),
    ("    finish();", "    use(&index);"),
    ("    finish();", "    use(index);"),
    ("extern unsigned char table[];", "extern volatile unsigned char table[];"),
    ("extern unsigned char table[];", "extern unsigned char other[];"),
    ("        index = table[0];", "        { int index = 0; use(index); }\n        index = table[0];"),
    ("        index = table[0];", "        index = table[0] + 1;"),
    ("    index = table[1];", "    index = index + table[1];"),
    ("    __typeof__(*table + 0) index;", "    int n;\n    __typeof__(*table + 0) index;"),
    ("    __typeof__(*table + 0) index;", "    n = 1;\n    __typeof__(*table + 0) index;"),
    ("    __typeof__(*table + 0) index;", "    __typeof__(*table + 0) index;\n    __typeof__(*table + 0) other;"),
    ("    index = table[1];\n    use(index);", "    index = table[1];\n    other = index;\n    other = table[2];\n    use(other);\n    use(index);"),
    ("index", "idx"),
    ("void f", "static void f"),
    ("int c", "int c, int d"),
    ("    finish();", "    finish(); return;"),
    ("    if (c) {", "    while (c) {"),
]
HEADERS = ["", "", "", "", "", '#include "unknown.h"', "#define index other", "#define K 1", "int q;", "#define finish() done()"]
FLAGS = [None, None, [], ["-O2"], ["-DX=1"], ["-include", "a.h"], ["@args"], ["-Wp,-x"], ["-Xpreprocessor"]]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 2, 3))
    if rng.random() < .03:
        src += "\nint n = __LINE__;"
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return [src, rng.choice(["f"] * 19 + ["g"]), rng.choice(HEADERS), rng.choice(FLAGS)]


FUNCTIONS = {"typeof_goto_web_split.variants": args}
