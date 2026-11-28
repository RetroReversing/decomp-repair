"""Generators for switch_default_tail_repairs (tests/module_diff.py): a `default:` arm that starts with a label some case `goto`s, ends in
`break;` and is followed by more cases."""
from . import common
from .wave3_m_common import func


def args(rng):
    lab = rng.choice(["Lend", "Ltail", "done"])
    tail = rng.choice(["        x = 1;", "        x = 1; y = 2;", "        if (a) { b = 1; }", "        foo();", "        for (;;) { break; }", "        x = 1;\n        break;\n        y = 2",
                       "        while (a) { if (b) break; }", "        x = 1", "        do { z++; } while (0);", "        switch (q) { case 1: break; }"])
    default_form = rng.choice([f"default:\n        {lab}:\n{tail}\n        break;", f"default: {lab}:\n{tail}\n        break;", f"default:\n        other:\n{tail}\n        break;",
                               f"default:\n{tail}\n        break;", f"default:\n        {lab}:\n{tail}\n        return;"])
    goto = rng.choice([f"goto {lab};"] * 6 + ["goto nowhere;", "x = 5;"])
    case_a = rng.choice([f"case 1:\n        {goto}", f"case 2: {goto}", "case 1: x = 1; break;", f"case 7:\n        {goto}\n        break;"])
    case_b = rng.choice([f"case 3:\n        {goto}", "case 4: y = 1; break;", f"case 5:\n        if (q) {{ {goto} }}\n        break;", ""])
    case_b = case_b or f"case 9:\n        {goto}"
    order = rng.choice([[default_form, case_a, case_b]] * 3 + [[case_a, default_form, case_b]] * 5 + [[case_a, case_b, default_form], [case_a, default_form]])
    sw = "    switch (v) {\n    " + "\n    ".join(c for c in order if c) + "\n    }"
    pre = rng.choice(["    x = 0;\n", "    x = 0;\n", "    x = 0;\n", "    if (a) {\n    ", "    ;\n", "    ", "    }\n"]) if rng.random() < .9 else ""
    pre = pre if not pre.endswith("{\n    ") else "    {\n"
    body = pre + sw + ("\n    }" if pre.strip() == "{" else "")
    if rng.random() < .06:
        body = "#if 1\n" + body + "\n#endif"
    if rng.random() < .08:
        body += "\n    " + common.c_text(rng, 4)
    if rng.random() < .08:
        body = body.replace("after_switch_tail", "") + "\n    int after_switch_tail;"
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "missing"]


FUNCTIONS = {"switch_default_tail_repairs.variants": args}
