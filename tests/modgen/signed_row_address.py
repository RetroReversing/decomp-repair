"""Generators for signed_row_address: row[idx] as (u16 *)((idx * stride) + (u32)row)."""
from . import common

NAMES = ["func_80001234", "lookup", "draw"]
BASE_HDR = "typedef signed char s8;\ntypedef unsigned short u16;\ntypedef unsigned int u32;\n"


def source(rng, name):
    lines = []
    if rng.random() < 0.08:
        lines.append(rng.choice(["#include <x.h>", "#define s8 1", "#define r 1"]))
    lines.append(f"void {name}(void) {{")
    n_sites = rng.randint(1, 6)
    for k in range(n_sites):
        w = rng.choice(["10", "4", "8388607", "8388608", "99999999", "99999999999999999999"])
        if rng.random() < 0.03:
            w = "1" + "0" * 4305
        d, r, idx = f"d{k}", f"r{k}", f"i{k}"
        if rng.random() < 0.1:
            lines.append(f"    s8 a{k}, {idx};")
        elif rng.random() < 0.1:
            lines.append(f"    if (1) {{ s8 {idx}; }}")
        elif rng.random() < 0.1:
            lines.append(f"    typeof(a) {idx};")
        else:
            lines.append(f"    s8 {idx};")
        lines.append(f"    u16 *{d};")
        lines.append(f"    u16 (*{r})[{w}];")
        if rng.random() < 0.1:
            lines.append(f"    if (1) {d} = {r}[{idx}];")
        else:
            lines.append(f"    {d} = {r}[{idx}];")
    if rng.random() < 0.08:
        lines.append(rng.choice(["    volatile s32 v;", "    goto *p;", "    asm(\"nop\");"]))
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
        ["-mgp32", "-O1"],
        ["-mgp32", "-mabi=32"],
        ["-mgp32", "-mabi=o32"],
        "-mgp32 -O2",
        ["-mgp32", "-DNO=1"],
        ["-mgp32", "-mgp64"],
        ["-mgp32", "-mabi=64"],
        ["-O2"],
        [None, "-mgp32"],
        ["-mgp64", None],
        None,
    ])
    a.append(fl)
    return a


FUNCTIONS = {"signed_row_address.variants": args}
