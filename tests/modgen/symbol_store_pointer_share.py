"""Generators for symbol_store_pointer_share (tests/module_diff.py): a loop store into an extern table, and another indexed use."""
from . import common


def args(rng):
    name = rng.choice(["func_80001000", "load", "f"])
    sym = rng.choice(["D_tab", "D_80002000", "tbl"])
    kind = rng.choice(["s32", "u8", "unsigned short", "struct Foo", "s32 *", "const u16"])
    decl = f"extern {kind} {sym}[{rng.choice(['8', '', '4'])}];"
    where = rng.choice(["source", "source", "header"])
    store = rng.choice([f"{sym}[i] = cnt;", f"{sym}[i + 1] = 0;", f"    {sym}[1] == 2;", f"{sym}[i] += 2;", f"x = {sym}[i];"])
    other = rng.choice([f"x = {sym}[0];", f"y = {sym}[i];", f"{sym}[2] = 1;", f"foo({sym}[0]);", f"a.{sym}[0] = 1;"])
    loop = rng.choice(["for (i = 0; i < n; i++) {", "while (n) {", "if (a) {", "for (;;) {"])
    inner = rng.choice([f"        {store}\n", f"        if (c) {{\n            {store}\n        }}\n", f"        g(); {store}\n", f"        {store}\n        {common.c_text(rng, 3)}\n"])
    decls = rng.choice(["    s32 i;\n    s32 cnt;\n", "    s32 i;\n", "", "    s32 i = 0;\n    u8 *q;\n"])
    after = rng.choice([f"    {other}\n", f"    {other}\n    {other}\n", f"    if (b) {{\n        {other}\n    }}\n", ""])
    before = rng.choice(["", f"    {other}\n"])
    body = f"{decls}{before}    {loop}\n{inner}    }}\n{after}"
    src = f"s32 {name}(s32 n) {{\n{body}}}\n"
    header = ""
    if where == "header":
        header = decl + "\n"
    else:
        src = decl + "\n" + src
    if rng.random() < .1:
        src = src.replace(sym, sym + "_p", 1) if rng.random() < .5 else src + f"\nint {sym}_p;\n"
    return [src, name if rng.random() < .95 else "other", header]


FUNCTIONS = {"symbol_store_pointer_share.variants": args}
