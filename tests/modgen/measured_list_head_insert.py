"""Generators for measured_list_head_insert (tests/module_diff.py): KMC list-insertion rows and the self-linking m2c draft with its record typedef."""
from .wave5_l_common import wrap

NAME = "func_80001234"


def variants(rng):
    head, callee = rng.choice([("D_80002000", "func_80003000"), ("gHead", "link")])
    target = [f"lui $a1, %hi({head})", f"addiu $a1, $a1, %lo({head})", "sw $s1, 4($s0)", "lw $v1, ($a1)", "move $a0, $v0", "sh $s2, 8($s0)", "sw $v1, ($s0)",
              f"jal {callee}", "sw $s0, ($a1)"]
    cand = [f"lui $at, %hi({head})", "sw $s1, 4($s0)", f"sw $s0, %lo({head})($at)", "sw $s0, ($s0)", "move $a0, $v0", "sh $s2, 8($s0)", f"jal {callee}", "nop"]
    if rng.random() < .1:
        target[5] = "sh $s2, 10($s0)"
    if rng.random() < .1:
        cand[3] = "sw $s0, 4($s0)"
    if rng.random() < .1:
        cand[2] = "sw $s0, %lo(other)($at)"
    rows = [[" ", "nop", "nop"] for _ in range(rng.randint(8, 16) if rng.random() > .08 else 2)]
    for i in range(max(len(target), len(cand))):
        rows.insert(rng.randint(0, len(rows)) if False else len(rows), ["|", target[i] if i < len(target) else "", cand[i] if i < len(cand) else ""])
    node, a1, a2, ty, saved = rng.choice([("arg0", "arg1", "arg2", "__repair_node", "temp_s1"), ("n", "a", "b", "Rec", "r")])
    sp = lambda: rng.choice([" ", "\n    ", "  "])
    draft = (f"(({ty} *){node})->field_4 = {a1};{sp()}(({ty} *){node})->field_8 = {a2};{sp()}{head} = {node};{sp()}(({ty} *){node})->field_0 = (void *) {head};{sp()}"
             f"{callee}({saved}, &{head});")
    if rng.random() < .07:
        draft = draft.replace(f"{head} = {node}", f"{head} = other")
    pre = f"    {saved} = {callee}(1);\n" if rng.random() > .08 else ""
    if rng.random() < .05:
        pre += pre
    td = f"typedef struct {{ void *field_0; int field_4; short field_8; }} {ty};\n" if rng.random() > .06 else ""
    ex = f"extern void *{head};\n" if rng.random() > .06 else ""
    sig_t = rng.choice(["s32", "s32", "u32"])
    src = wrap(rng, NAME, f"    s32 {saved};\n" + pre + "    " + draft, td + ex, "void", f"void *{node}, {sig_t} {a1}, s16 {a2}")
    return [src, NAME, "", rows]


FUNCTIONS = {"measured_list_head_insert.variants": variants}
