"""Generators for idle_arm_local_merge: merge an idle-arm local into an earlier same-typed local."""
from . import common

NAMES = ["func_80001000", "score_table", "f"]


def source(rng, name):
    lines = [f"s32 {name}(s32 flag, s32 n) {{"]
    n_pairs = rng.randint(1, 5)
    for k in range(n_pairs):
        ty = rng.choice(["s32", "u32"])
        other_ty = "u32" if rng.random() < 0.15 else ty
        a_name = f"var_s{k}" if rng.random() < 0.6 else f"early_{k}"
        b_name = f"var_s{k}_2" if a_name.startswith("var_") else f"late_{k}"
        lines.append(f"    {ty} {a_name};")
        lines.append(f"    {other_ty} {b_name};")
        lines.append(f"    {a_name} = 0x50;")
        if rng.random() < 0.12:
            lines.append("    for (n = 0; n < 4; n++) {")
        elif rng.random() < 0.12:
            lines.append("    while (n > 0) {")
        elif rng.random() < 0.12:
            lines.append("    do {")
        lines.append("    if (flag != 0) {")
        if rng.random() < 0.12:
            lines.append(f"        {b_name} = {b_name} + 1;")
        else:
            lines.append(f"        {b_name} = 0x32;")
        lines.append(f"        use({b_name});")
        if rng.random() < 0.35:
            lines.append("        return 1;")
        lines.append("    } else {")
        lines.append(f"        use({a_name});")
        lines.append("    }")
        if lines[-10].strip().startswith(("for ", "while ")):
            lines.append("    }")
        elif lines[-10].strip().startswith("do "):
            lines.append("    } while (0);")
        if rng.random() < 0.2:
            lines.append(f"    use({a_name});")
    if rng.random() < 0.08:
        lines.append("    lbl:\n    if (flag) { flag++; }\n    goto lbl;")
    lines.append("    return 0;")
    if rng.random() < 0.12:
        lines.append("    " + common.c_text(rng, 2).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"idle_arm_local_merge.variants": args}
