"""Generators for goto_load_weight: do { ... } while (0) weight scopes around indexed loads in goto loops."""
from . import common

NAMES = ["func_80001234", "step", "run"]
BAD_FLAGS = ["-DTEST=1", "-include foo.h", "-imacros bar.h", "-Wp,-MD", "-Xpreprocessor", "@rsp"]


def source(rng, name):
    lines = []
    if rng.random() < 0.12:
        lines.append(rng.choice([
            "#define do 1",
            "#define while 1",
            "#define x 1",
            "#define t 1",
            "#define UNUSED 1",
            "#define MULTI \\\n    x",
            "#include <foo.h>",
            "#include_next <bar.h>",
            "#import <baz.h>",
        ]))
    lines.append(f"void {name}(u8 *t, s32 n) {{")
    lines.append("    s32 i = 0; s32 x;")
    n_loops = rng.randint(1, 3)
    for k in range(n_loops):
        lbl = rng.choice(["loop", f"L{k}", "case", "default"])
        same_line = rng.random() < 0.35
        n_loads = rng.randint(1, 18 if n_loops == 1 else 4)
        open_tok = f"    {lbl}: {{"
        if same_line:
            lines.append(f"{open_tok} x = *(t + i);")
            n_loads -= 1
        else:
            lines.append(open_tok)
        for j in range(n_loads):
            r = rng.random()
            if r < 0.65:
                cmt = " /* c */ " if rng.random() < 0.2 else ""
                lines.append(f"        x = {cmt}*(t + i);")
            elif r < 0.78:
                lines.append("        if (n)\n        x = *(t + i);")
            elif r < 0.88:
                lines.append("        inner:\n        x = *(t + i);")
            else:
                lines.append("        x = *(t + i++);")
        if rng.random() < 0.08:
            lines.append("#ifdef FOO\n        x = 1;\n#endif")
        if rng.random() < 0.05:
            lines.append("    ")  # unclosed brace when closing omitted below
        else:
            lines.append("    }")
        if rng.random() < 0.82:
            lines.append(f"    if (n--) goto {lbl};")
    if rng.random() < 0.15:
        lines.append("    " + common.c_text(rng, 4).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    a = [source(rng, fn), name]
    arity = rng.random()
    if arity < 0.2:
        return a
    hdr = rng.choice(["", "typedef int s32;", "#include \"a.h\"", "#define do 1", "#define i 0", None])
    a.append(hdr)
    if arity < 0.5:
        return a
    fl = rng.choice([
        None,
        [],
        ["-O1", "-G0"],
        "-O1",
        "@",
        [rng.choice(BAD_FLAGS)],
        [None, "-O1"],
    ])
    a.append(fl)
    return a


FUNCTIONS = {"goto_load_weight.variants": args}
