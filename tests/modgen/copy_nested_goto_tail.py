"""Generators for copy_nested_goto_tail (tests/module_diff.py): the module's test source (a labelled `M2C_FIELD(p, u8 *, 8) = 0U;`
inside a nested if arm, reached by a goto from the sibling arm) mutated so the copy fires and each guard declines."""
from . import common

CONSTANTS = common.test_constants("copy_nested_goto_tail")
SOURCE, HEADER = CONSTANTS["SOURCE"], CONSTANTS["HEADER"]
EDITS = [
    ("= 0U;\n        }", "= 0U; h();\n        }"), ("        }\n    } else", "        } h();\n    } else"), ("if (y) { h(); } else", "while (y) { h(); }"),
    ("label:      M2C_FIELD", "label:      /* c */ M2C_FIELD"), ("u8 *", "u16 *"), ("= 0U;", "= 1U;"), ("= 0U;", "= 0;"), ("(p, u8 *, 8)", "(q, u8 *, 8)"),
    ("char *p", "char p"), ("char *p", "char *q"), ("    h();\n}", "    h();\n    h();\n}"), ("if (y) { goto label; }", "if (y) { goto label; } if (x) goto label;"),
    ("label", "decomp_tail_join"), ("    h();\n}", "decomp_tail_join: h();\n}"), ("if (y) { goto label; }", "if (y) { y = 1; goto label; }"),
    ("    if (x) {", "    int z;\n    if (x) {"), ("char *p, int x, int y", "char *p, int x, int y, char *q"), ("        h();\n    }", "        h();\n        goto label;\n    }"),
    ("    } else {\n        if (y)", "    } else if (x > 2) {\n        h();\n    } else {\n        if (y)"), ("0U", "0x0u"), ("8)", "0x10)"),
    ("        if (y) { h(); } else {", "        if (y) { h(); } else {\n            if (x) { k(); }"), ("label:      ", "label:\n            "), ("label:      ", "other:      "),
]
HEADERS = [HEADER, HEADER, HEADER, HEADER, "", HEADER + "\n#define p q", HEADER + "\n#define K 1", "#define M2C_FIELD(a, b, c) a"]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, rng.choice(["f"] * 19 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"copy_nested_goto_tail.variants": args}
