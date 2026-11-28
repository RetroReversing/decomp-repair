"""Generators for wrapper_boundary_shift (tests/module_diff.py)."""
from .wave3_m_common import func

WRAPS = ["    do { a[i] = y; } while (0);", "    do { do { s = 1; } while (0); } while (0);", "    do { do { do { s = 1; } while (0); } while (0); } while (0);",
         "    do { a[i] = y; } while (0); ", "\tdo { x(); } while (0);", "    do { do { s = 1; } while (0);", "    do { { } } while (0);", "    do { x; } while (0); } while (0);"]
SIMPLE = ["    b[0][i] = q;", "    x = 1;", "    foo();", "    if (a) b();", "    return;", "    #define X", "    y = 2; // c", "    do { z = 3; } while (0);", "    int k;"]
GUARDS = ["    if (n > 0) {\n        for (k = 0; k < n; k++) {\n            a[k] = 0;\n        }\n    }",
          "    if (n > 0) { for (k = 0; k < n; k++) { a[k] = 0; } }",
          "    if (n > 0) {\n        for (k = 0; k < n; k++) {\n            a[k] = 0;\n        }\n        x = 1;\n    }",
          "    if (n > 0) {\n        for (k = 0; k < n;",
          "    if (n > 0) {\n        for (k = 0; k < n; k++)\n            a[k] = 0;\n    }",
          "    if (n > 0) {\n        for (k = 0; j < n; k++) {\n            a[k] = 0;\n        }\n    }"]


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 6)):
        r = rng.random()
        lines.append(rng.choice(WRAPS) if r < .4 else rng.choice(SIMPLE) if r < .8 else rng.choice(GUARDS))
    if rng.random() < .8:
        lines.insert(rng.randint(0, len(lines)), rng.choice(WRAPS[:3]))
        lines.insert(rng.randint(0, len(lines)), rng.choice(SIMPLE[:3]))
        lines.insert(rng.randint(0, len(lines)), rng.choice(GUARDS[:3]))
    src = func(rng, "\n".join(lines))
    return [src, "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"wrapper_boundary_shift.variants": variants}
