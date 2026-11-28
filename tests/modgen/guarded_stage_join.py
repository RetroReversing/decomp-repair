"""Generators for guarded_stage_join (tests/module_diff.py)."""
from . import common

NAMES = ["pick", "func_80002000", "load_tex"]
PERTURB = [None] * 8 + [
    "other_goto", "stage_reads_local", "mismatch_ws_diff_val", "ws_match", "call_rhs", "cast_rhs",
    "goto_leave", "return_empty", "no_goto", "missing", "stub", "tail_eof", "tail_brace",
    "comment", "prefix_ident", "unicode",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    if p == "stub":
        return f"INCLUDE_ASM(\"asm/nonmatchings\", {name});\n"
    if p == "no_goto":
        return f"s32 {name}(s32 a) {{\n    return a + 1;\n}}\n"
    var = rng.choice(["var_v0", "t", "v0"])
    lbl = rng.choice(["block_4", "join", "done"])
    first = "gReady /* c */ != 0" if p == "comment" else rng.choice(["gReady != 0", "a > 0"])
    second = rng.choice(["gLast == a", "b < 4"])
    if p == "stage_reads_local":
        second = f"gLast == {var}"
    elif p == "prefix_ident":
        second = f"{var}_next == 1"
    rhs = "a * 2"
    if p == "call_rhs":
        rhs = "helper(a)"
    elif p == "cast_rhs":
        rhs = "M2C(u32) + a"
    elif p == "unicode":
        rhs = "a /* α */ * 2"
    stage = f"{var} = {rhs};"
    again = stage
    if p == "ws_match":
        again = f"{var}   =\t{rhs} ;"
    elif p == "mismatch_ws_diff_val":
        again = f"{var} = a;"
    leave = "return 0;"
    if p == "goto_leave":
        leave = "goto exit_early;"
    elif p == "return_empty":
        leave = "return;"
    extra_goto = "    if (a < 0) {\n        goto " + lbl + ";\n    }\n" if p == "other_goto" else ""
    tail = f"    return {var} + a;\n}}\n"
    if p == "tail_eof":
        tail = ""
    elif p == "tail_brace":
        tail = f"return {var}; }}\n"
    return (
        f"s32 {name}(s32 a, s32 b) {{\n"
        f"    s32 {var};\n"
        f"{extra_goto}"
        f"    if ({first}) {{\n"
        f"        {stage}\n"
        f"        if ({second}) {{\n"
        f"            {leave}\n"
        f"        }}\n"
        f"        goto {lbl};\n"
        f"    }}\n"
        f"    {again}\n"
        f"{lbl}:\n"
        f"{tail}"
    )


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"guarded_stage_join.variants": args}
