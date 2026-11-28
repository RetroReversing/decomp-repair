"""Generators for guarded_search_return: rewrite guarded `for (;;)` search into a `while` loop."""
from . import common

NAMES = ["func_80001000", "find_char", "f"]


def source(rng, name):
    lines = [f"char *{name}(char *p, int c) {{"]
    n_sites = rng.randint(1, 3)
    for _ in range(n_sites):
        cond_pair = rng.choice([
            ("*p != 0", "*p == 0"),
            ("!done", "done"),
            ("p < end", "!(p < end)"),
            ("x == 0", "x != 0"),
            ("*p != 0", "*p != 1"),
        ])
        skip_cond = rng.choice(["*p != c", "p->k == c", "!ready"])
        ret_val = rng.choice(["NULL", "0", "(char *)0"])
        ret2 = ret_val if rng.random() < 0.85 else "p"
        step_stmt = rng.choice(["            p += 1;\n            count++;", "            p++;", "            goto bad;", ""])
        found_stmt = rng.choice(["        mark(p);\n        return p;", "        return p;", "        if (1) { return p; }"])
        indent = "    " if rng.random() < 0.9 else "x:  "
        if rng.random() < 0.05:
            lines.append("    if (*p != 0) { for (;;) { if (*p != c) { p++; if (*p == 0")
        else:
            lines.append(f"{indent}if ({cond_pair[0]}) {{")
            lines.append("        for (;;) {")
            lines.append(f"            if ({skip_cond}) {{")
            if step_stmt:
                lines.append(step_stmt)
            lines.append(f"                if ({cond_pair[1]}) {{")
            lines.append(f"                    return {ret_val};")
            lines.append("                }")
            lines.append("                continue;")
            lines.append("            }")
            lines.append("            break;")
            lines.append("        }")
            lines.append(found_stmt)
            lines.append("    }")
            lines.append(f"    return {ret2};")
    if rng.random() < 0.12:
        lines.append("    " + common.c_text(rng, 2).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"guarded_search_return.variants": args}
