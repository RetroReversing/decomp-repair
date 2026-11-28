"""Generators for call_run_weight_scope (tests/module_diff.py): runs of three to eight calls."""
from .wave3_m_common import func

CALLEES = ["osSyncPrintf", "diag", "report", "g", "FOO", "log_it"]


def call(rng, callee):
    args = rng.choice(["", "1", "a, b", "\"x\", 3", "(1 + 2), f(3)", "0x10"])
    end = rng.choice([";", " ;", ";", ""])
    return f"{callee}({args}){end}"


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        callee = rng.choice(CALLEES)
        for _ in range(rng.randint(2, 9)):
            if rng.random() < .1:
                callee = rng.choice(CALLEES)
            lines.append("    " + call(rng, callee))
        if rng.random() < .4:
            lines.append("    " + rng.choice(["x = 1;", "if (c) { h(); }", "return;", "while (a) { b(); }", "{ k(); k(); k(); }"]))
    body = "\n".join(lines)
    if rng.random() < .35:
        body = "    if (c) {\n" + body + "\n    }"
    if rng.random() < .05:
        body += "\n    {"
    header = rng.choice(["", "", "#define FOO(x) x\n", "#undef g\n", "int __LINE__x;"])
    if rng.random() < .03:
        header += " __LINE__"
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "nothere", header]


FUNCTIONS = {"call_run_weight_scope.variants": variants}
