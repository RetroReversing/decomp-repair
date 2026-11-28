"""Generators for debug_boundary_repairs (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func
from decomprepair import debug_boundary_repairs as M

STMTS = ["x = 1;", "y = a / b;", "f(a, b);", "g();", "z = a >> 2;", "for (i = 0; i < 4; i++) { h(i); }", "if (k) { q(); } else { r(); }",
         "w = a + b;", "h(k(1), 2);", "p->v = 3;", "return;", "/* c ; */ n = 2;", "label: x = 2;", "u = a << 3;"]
FLAGS = ["-g", "-O2", "-g0", "-g1", "-g2", "-g3", "-ggdb", "-ggdb0", "-ggdb3", "-G0", "-mips2", "-gx", "-gdb"]


def body(rng):
    lines = []
    for _ in range(rng.randint(1, 9)):
        s = rng.choice(STMTS)
        if rng.random() < .1:
            s = rng.choice(["#define X 1", "#if 0", "#endif", "# 5"])
        lines.append(rng.choice(["    ", "  ", "\t", ""]) + s + rng.choice(["", "", " ", "  "]))
    return rng.choice(["\n", " ", "\n\n"]).join(lines)


def src(rng):
    b = body(rng)
    if rng.random() < .05:
        b += "\n" + common.c_text(rng, 4)
    if rng.random() < .05:
        b += "\n    x = __LINE__;"
    return func(rng, b)


def variants(rng):
    flags = [rng.choice(FLAGS) for _ in range(rng.choice([0, 1, 1, 2, 3]))]
    name = "func_80001234" if rng.random() < .95 else "missing"
    header = rng.choice(["", "", "#define FOO 1\n", "# line 4\n", "#define K(x) x\n"])
    offset = rng.choice([0] * 20 + [1, 2, 5, -1])
    limit = rng.choice([None, 12, 12, 3, 1, 12, 12, 100, 12] + [12] * 10 + [0])
    return [src(rng), name, flags, header, offset, limit]


def pairs_body(rng):
    lines = []
    for _ in range(rng.randint(1, 6)):
        lines.append("    " + rng.choice(["f(a);", "g(b, c(d));", "h();", "x = 1;", "FOO(1);", "k(1) + 2;", "w((a);"]))
    return rng.choice(["\n", " ", "\n\n", "  \n  "]).join(lines)


def pairs(rng):
    name = "func_80001234" if rng.random() < .95 else "missing"
    s = func(rng, pairs_body(rng))
    if rng.random() < .1:
        s = s.replace("{", "{ \\\n", 1)
    header = rng.choice(["", "", "#define FOO(x) x\n", "#define g 1\n", "# define h 2\n"])
    return [s, name, header]


def _variants(source, name, flags, header, offset, limit):
    try:
        return M.variants(source, name, flags, header, offset=offset, limit=limit)
    except ValueError:
        return NotImplemented


WRAPPERS = {"debug_boundary_repairs.variants": _variants}
FUNCTIONS = {"debug_boundary_repairs.variants": variants, "debug_boundary_repairs.call_pairs": pairs}
