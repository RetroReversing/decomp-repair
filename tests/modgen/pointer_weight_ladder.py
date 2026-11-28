"""Generators for pointer_weight_ladder (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80001234", "dispatch_audio"]
TYPES = ["void", "char", "s8", "u8", "s16", "u16", "s32", "u32", "int", "volatile u8", "u8 *"]
PERTURB = [None, None, None, None, "same_base", "bad_type", "init_decl", "deref", "if_prev", "else_prev",
           "no_decl", "missing", "stub", "start_body", "label_prev", "brace_prev", "multi", "comment", "unicode"]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    if p == "stub":
        return f"INCLUDE_ASM(\"asm/nonmatchings\", {name});\n"
    ty = rng.choice(TYPES[:8])
    if p == "bad_type":
        ty = rng.choice(["int", "u16 *", "f32"])
    ptr = rng.choice(["p", "ptr", "cur", "α_ptr" if p == "unicode" else "dst"])
    base = ptr if p == "same_base" else rng.choice(["arg", "buf", "src", "base_p"])
    off = rng.choice(["4", "0x10", "0X1F", "8uL", "12ULL", "0"])
    decl = f"    {ty} *{ptr};\n"
    if p == "init_decl":
        decl = f"    {ty} *{ptr} = 0;\n"
    elif p == "no_decl":
        decl = ""
    elif p == "bad_type" and ty == "u16 *":
        decl = f"    {ty} *{ptr};\n"
    elif ty == "volatile u8":
        decl = f"    void *volatile {ptr};\n"

    stmt = f"{ptr} = {base} + {off};"
    if p == "deref":
        stmt = f"*{ptr} = {base} + {off};"
    elif p == "comment":
        stmt = f"{ptr} /* c */ = {base} + /* off */ {off};"

    if p == "start_body":
        body = f" {stmt}\n"
        decl = ""
    elif p == "if_prev":
        body = f"{decl}    if (cond)\n        {stmt}\n"
    elif p == "else_prev":
        body = f"{decl}    if (cond) {{ use(); }} else\n        {stmt}\n"
    elif p == "label_prev":
        body = f"{decl}done:\n    {stmt}\n"
    elif p == "brace_prev":
        body = f"{decl}    {{ use(); }}\n    {stmt}\n"
    elif p == "multi":
        decl2 = f"    {rng.choice(TYPES[:8])} *q;\n"
        body = f"{decl}{decl2}    {stmt}\n    q = {ptr} + 0x20;\n"
    else:
        body = f"{decl}    {stmt}\n"
    noise = "" if rng.random() < 0.7 else f"    /* {common.c_text(rng, 2)} */\n"
    return f"void {name}(void *{base}, int cond) {{\n{body}{noise}    use({ptr});\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"pointer_weight_ladder.variants": args}
