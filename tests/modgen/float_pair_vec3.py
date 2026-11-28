"""Generators for float_pair_vec3: local f32/float [2] arrays used only at [0] and [1]."""
from . import common

NAMES = ["func_80001234", "draw_quad", "emit"]


def source(rng, name):
    lines = [f"void {name}(s32 mode) {{"]
    n_arrays = rng.randint(1, 6)
    for k in range(n_arrays):
        ty = rng.choice(["f32", "float"])
        arr = f"vec{k}"
        sp = rng.choice(["", " "])
        if rng.random() < 0.08:
            lines.append(f"    /* {ty} {arr}[2]; */")
            continue
        if rng.random() < 0.08:
            lines[0] += f" {ty} {arr}[2];"
        else:
            lines.append(f"    {ty} {arr}[{sp}2{sp}];")
        mode_k = rng.random()
        if mode_k < 0.55:
            lines.append(f"    {arr}[0] = 1.0f;")
            lines.append(f"    {arr}[1] = 2.0f;")
            if rng.random() < 0.4:
                lines.append(f"    use({arr}[ 0 ], {arr}[1]);")
        elif mode_k < 0.68:
            lines.append(f"    {arr}[0] = 1.0f;")
        elif mode_k < 0.78:
            lines.append(f"    {arr}[1] = 2.0f;")
        elif mode_k < 0.86:
            lines.append(f"    {arr}[0] = 1.0f; {arr}[2] = 3.0f;")
        elif mode_k < 0.93:
            lines.append(f"    {arr}[0] = 1.0f; put({arr});")
        else:
            lines.append(f"    {arr}[mode] = 1.0f;")
    if rng.random() < 0.08:
        lines.append("#if 0\n    f32 x;\n#endif")
    if rng.random() < 0.05:
        lines.append("    ns::foo();")
    if rng.random() < 0.2:
        lines.append("    " + common.c_text(rng, 4).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "missing_fn"
    return [source(rng, fn), name]


FUNCTIONS = {"float_pair_vec3.variants": args}
