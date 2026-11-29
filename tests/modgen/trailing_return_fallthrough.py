"""Generators for trailing_return_fallthrough (tests/module_diff.py): the nested state-machine function of
tests/test_trailing_return_fallthrough.py and its small unrelated one, with defaults, ternaries, guards, headers and flags varied."""
import random

from modgen.common import mutate

SOURCE = """
typedef unsigned char u8;
int check_a(u8);
int check_b(u8);

u8 evaluate(u8 state, u8 k, u8 x, u8 y, u8 f1, u8 f2, u8 f3, u8 f4) {
    u8 r1;
    u8 r2;
    if (state == 0) {
        if (k < 5) {
            r1 = check_a(x);
            r2 = check_a(y);
            if (r1 && r2) {
                if (f1) {
                    return check_a(x) ? 3 : 2;
                }
                return 3;
            }
            if (r1) {
                if (f1) {
                    return 2;
                }
                if (f2) {
                    return check_a(x) ? 2 : 0;
                }
                return 2;
            }
            return 0;
        } else if (k == 45) {
            if (check_a(x)) {
                if (y == 1) {
                    return 1;
                }
            }
        }
        return 0;
    } else if (state == 60) {
        r1 = check_a(x);
        r2 = check_b(y);
        if (r1 && r2) {
            if (f1 && f3) {
                return (f1 && r2) ? 3 : 1;
            }
            if (f1 && f4) {
                f1 = check_a(x);
                f4 = check_b(y);
                if (f1 && f4) {
                    return 3;
                }
                if (f1) {
                    return 2;
                }
                if (f4) {
                    return 1;
                }
                return 0;
            }
            if (f2 && f3) {
                f2 = check_a(x);
                f3 = check_b(y);
                if (f2 && f3) {
                    return 3;
                }
                if (f2) {
                    return 1;
                }
                if (f3) {
                    return 2;
                }
                return 0;
            }
            if (f1) {
                return check_a(x) ? 3 : 1;
            }
            return 3;
        }
        return 0;
    } else if (state == 120) {
        if (x == 0xFF || y == 0xFF) {
            return 0;
        }
        {
            if (k < 5) {
                f1 = check_a(x);
                r2 = check_a(y);
                if (f1 && r2) {
                    return 2;
                }
                return 0;
            } else if (k == 43) {
                return (check_b(x) && y == 1) ? (2) : (0);
            }
            return 0;
        }
    }
    return 0;
}
"""

UNRELATED = """
int pick(int a, int b) {
    if (a > 0) {
        if (b == 1) {
            return 2;
        }
        if (b == 2) {
            return 3;
        }
        return 1;
    }
    return 0;
}
"""

SMALL = """
int pick(int a, int b) {
    if (a > 0) {
        if (b == 1) {
            return 2;
        }
        return 0;
    }
    if (a < -3) {
        return b ? 5 : 0;
    }
    return 0;
}
"""

EDITS = [("u8 r1;", "volatile u8 r1;"), ("u8 r1;", "u8 r1;\nlabel_here:"), ("return 0;\n}\n\"\"\"", "return 0;\n}"), ("? 2 : 0", "? 2 : 1"), ("? 2 : 0", "? 0 : 2"),
         ("? 3 : 2", "? 3 : 0"), ("(2) : (0)", "(2) : (1)"), ("return 3;\n            }\n            if (r1)", "return 0;\n            }\n            if (r1)"),
         ("    return 0;\n}\n", "    return 7;\n}\n"), ("    return 0;\n}\n", "    return 0x0;\n}\n"), ("    return 0;\n}\n", "    return (0);\n}\n"),
         ("    return 0;\n}\n", "    return 00;\n}\n"), ("    return 0;\n}\n", "    return -0;\n}\n"), ("    return 0;\n}\n", "    return - 1;\n}\n"),
         ("    return 0;\n}\n", "    return 0U;\n}\n"), ("    return 0;\n}\n", "    return x;\n}\n"), ("    return 0;\n}\n", "    return 0;\n    foo();\n}\n"),
         ("return 1;\n                }\n            }", "return 010;\n                }\n            }"), ("check_a(x) ? 3 : 2", "check_a(x) ? 3 : 2 ? 1 : 0"),
         ("(f1 && r2) ? 3 : 1", "(f1 && r2) ? (3) : (1)"), ("} else if (state == 120) {", "} else if (state == 120) {\n        goto done;"), ("case", "cas"),
         ("return 2;\n                }\n                if (f2) {", "return 2;\n                } else {\n                    return 0;\n                }\n                if (f2) {"),
         ("if (f3) {\n                    return 2;\n                }\n                return 0;", "if (f3) {\n                    return 2;\n                }")]
HEADERS = [""] * 12 + ["#define check_a(v) ((v) + 1)", '#include "custom.h"', "#define Z 0", "#define W (3)"]
FLAGS = [[]] * 15 + [["-Dcheck_a=other"], ["-O2"], ["-include", "x.h"]]


def args(rng):
    base, name = rng.choice([(SOURCE, "evaluate")] * 4 + [(UNRELATED, "pick"), (SMALL, "pick")])
    src = mutate(rng, base, EDITS, (0, 0, 0, 1, 1, 2))
    return [src, rng.choice([name] * 30 + ["other"]), rng.choice(HEADERS), rng.choice(FLAGS)]


FUNCTIONS = {"trailing_return_fallthrough.variants": args}
