"""Generators for zero_running_max: rewrite `EXPR > 0U` against a running maximum and sink `= 0;` lines."""
from . import common

NAMES = ["func_80001000", "pick", "max_score"]


def source(rng, name):
    lines = [f"s32 {name}(s32 c) {{", "    s32 leader;", "    u32 best;", "    u32 best2;"]
    if rng.random() < 0.6:
        lines.append("    leader = 0;")
    if rng.random() < 0.55:
        lines.append("    if (c != 0) {")
        if rng.random() < 0.35:
            lines.append("        return 0;")
        if rng.random() < 0.25:
            lines.append("        goto join;")
        elif rng.random() < 0.2:
            lines.append("        goto out;")
        if rng.random() < 0.2:
            lines.append("        use(leader);")
        lines.append("    }")
        lines.append("join:")
    lines.append("    best = 0;")
    if rng.random() < 0.12:
        lines.append("    best = c;")
    cond_lhs = rng.choice(["scores[1]", "(u32) scores[1]", "(unsigned int) M2C_FIELD(scores, u32 *, 0)"])
    rhs_cast = rng.choice(["", "(u32) ", "(s32) ", "(int) "])
    guard = "(c != 0) && " if rng.random() < 0.5 else ""
    space = "" if rng.random() < 0.1 else " "
    if rng.random() < 0.05:
        # Unclosed if/brace to exercise TypeError -> "ni" path
        lines.append("    if (scores[1] > 0U" if rng.random() < 0.5 else "    if (scores[1] > 0U) { best = scores[1];")
    else:
        lines.append(f"    if ({guard}{cond_lhs} > 0U){space}{{")
        lines.append(f"        best = {rhs_cast}{cond_lhs.split(')')[-1].strip()};")
        lines.append("    }")
    if rng.random() < 0.4:
        lines.append("    best2 = 0;")
        lines.append("    if (scores[2] > 0U) {")
        lines.append("        best2 = scores[2];")
        lines.append("    }")
    lines.append("out:")
    lines.append("    return leader + best;")
    if rng.random() < 0.12:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"zero_running_max.variants": args}
