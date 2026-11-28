"""Generators for goto_load_increment_copy: tmp = *src + 1; ptr = src; value = tmp; goto label;."""
from . import common

NAMES = ["func_80001234", "advance", "parse"]
BASE_HDR = "typedef int s32;\n"


def source(rng, name):
    lines = []
    if rng.random() < 0.08:
        lines.append(rng.choice(["#include <x.h>", "#define tmp0 1", "#define s32 int"]))
    lines.append(f"void {name}(s32 cond) {{")
    n_sites = rng.randint(1, 4)
    for k in range(n_sites):
        tmp, src, ptr, val, lbl = f"tmp{k}", f"src{k}", f"ptr{k}", f"val{k}", f"done{k}"
        if rng.random() < 0.1:
            lines.append(f"    if (cond) {{ s32 {tmp}; }}")
        elif rng.random() < 0.08:
            lines.append(f"    typeof(cond) {tmp};")
        else:
            lines.append(f"    s32 {tmp};")
        lines.append(f"    s32 {val};")
        lines.append(f"    s32 *{src};")
        lines.append(f"    s32 *{ptr};")
        prefix = "    if (cond) " if rng.random() < 0.1 else "    "
        lines.append(f"{prefix}{tmp} = *{src} + 1;")
        lines.append(f"    {ptr} = {src};")
        lines.append(f"    {val} = {tmp};")
        lines.append(f"    goto {lbl};")
        if rng.random() < 0.1:
            lines.append(f"    {val} = {tmp};")
        if rng.random() < 0.1:
            lines.append(f"    foo(&{src});")
        if rng.random() < 0.1:
            lines.append(f"    if (cond && {src}) return;")
        if rng.random() < 0.85:
            lines.append(f"{lbl}: *{ptr} = {val};")
        else:
            lines.append(f"{lbl}: *{ptr} = 0;")
        if rng.random() < 0.08:
            lines.append(f"{lbl}: ;")
    if rng.random() < 0.15:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    a = [source(rng, fn), name]
    r = rng.random()
    if r < 0.15:
        return a
    hdr = rng.choice([BASE_HDR, BASE_HDR, "", None])
    a.append(hdr)
    if r < 0.30:
        return a
    fl = rng.choice([
        ["-O1"],
        "-O1",
        "@",
        ["-DFOO"],
        ["-include", "a.h"],
        [None],
        ["-DFOO", None],
        None,
    ])
    a.append(fl)
    return a


FUNCTIONS = {"goto_load_increment_copy.variants": args}
