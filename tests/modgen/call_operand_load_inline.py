"""Generators for call_operand_load_inline (tests/module_diff.py)."""
from .wave3_m_common import func

TS = ["v", "t", "p", "n"]
EXPRS = ["rec->verts", "a->b + 4", "arr[i]", "(s32) q", "g_table", "x = 3", "foo(1)", "(char *) y", "i++", "a == b", "*q", "\"s\\n\"", "z + 1"]
NEXT = ["hit(&a, &b, {t} + t[0] * 12, {t} + 4, &d);", "r = hit({t}, 1);", "if (hit({t} + 1, 2) & 0xFF) {{", "x = {t} + 1;", "bar((s32) {t}, 2);",
        "if ({t}) {{", "y = (foo)({t});", "bar({t}, {t});", "baz();", "s = ({t}) + hit(2);", "{t} = 1;", "if (x = hit({t}, 1)) {{"]


def variants(rng):
    lines = []
    for _ in range(rng.randint(0, 5)):
        t = rng.choice(TS)
        if rng.random() < .85:
            decl = rng.choice(["    s32 %s;", "    register s32 %s;", "    u8 *%s;"]) % t
            lines.append(decl)
        lines.append(f"    {t} = {rng.choice(EXPRS)};")
        lines.append("    " + rng.choice(NEXT).format(t=t))
        if rng.random() < .3:
            lines.append("    }")
        if rng.random() < .15:
            lines.append(f"    k = {t};")
    src = func(rng, "\n".join(lines))
    return [src, "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"call_operand_load_inline.variants": variants}
