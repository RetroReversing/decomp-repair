"""Generators for pointer_byte_offset (tests/module_diff.py): `p = base - 0xC0;` / `foo(base + 4)` on declared wide pointers, with byte pointers,
repeated and conflicting declarations, and sites in the places the repair refuses."""
from . import common

NAME = "func_80001234"
TYPES = ["s32", "u32", "s16", "f32", "u8", "unsigned  int", "double", "char", "s64"]
SITES = ["x = {p} - 0xC0;", "foo({p} + 4);", "return {p} + 8;", "x = {p} - 1u;", "y = *({p} + 4);", "x = a->{p} + 4;", "x = &{p} - 4;", "foo(1, {p} + 0x10, 2);",
         "x = (s8 *) {p} + 4;", "x = {p} + y;", "x = {p}[1] + 2;", "x = {p} + 4 * 2;", "x = {p}\n   - 12 ;", "x = f({p} + 3)(1);", "x = a - {p} + 4;"]


def variants(rng):
    ptrs = rng.sample(["base", "p", "var_a0", "q"], 3)
    types = {p: rng.choice(TYPES) for p in ptrs}
    sig_args = []
    decls = []
    for p in ptrs:
        where = rng.choice(["sig", "decl", "decl", "both", "none"])
        if where in ("sig", "both"):
            sig_args.append(f"{types[p]} *{p}")
        if where in ("decl", "both"):
            decls.append(f"    {rng.choice([types[p], types[p], rng.choice(TYPES)])} {rng.choice(['*', ' * ', '*'])}{p};\n")
    lines = []
    for _ in range(rng.randint(0, 6)):
        lines.append("    " + rng.choice(SITES).format(p=rng.choice(ptrs)) + "\n")
    if rng.random() < .1:
        lines.insert(0, "    // c\n")
    head = rng.choice(["void %s(%s) {", "s32 %s(%s)\n{"]) % (NAME, ", ".join(sig_args) or "void")
    body = "".join(decls) + "".join(lines)
    if rng.random() < .05:
        body = ""
    return ["".join(rng.choice(["", "", "int zz;\n"])) + head + "\n" + body + "}\n", NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"pointer_byte_offset.variants": variants}
