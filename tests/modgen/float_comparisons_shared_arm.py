"""Generators for float_comparisons_shared_arm: `if ((x != 1.0f) && (x != -1.0f)) { ... } else { ... }` in a function with a
`f32 x;` local and the target's two `c.eq.s` / `bc1t` pairs, with the usual spoilers (labels, returns, comments, macros)."""
from . import common

CONDS = ["(x != 1.0f) && (x != -1.0f)", "( x != 1.f ) && ( x != -1.f )", "(x != 1.0f) && (y != -1.0f)", "(x != 1.0f) || (x != -1.0f)",
         "(x != 1.0) && (x != -1.0f)", "x != 1.0f && x != -1.0f", "(x != .5F) && (x != 2.F)"]
ARMS = ["a = 1;", "foo(x);", "return;", "lbl: a = 2;", "break;", "{ b = 1; }", "/* c */ a = 3;", "// n\n a = 4;", "#if 1\n a = 5;\n#endif", "s = a ? b : c;", "goto end;", "a = 1; b = 2;"]
DECLS = ["f32 x;", "f32 x;", "f32 x; f32 x;", "volatile f32 x;", "f32 y;", "f32 x = 0;"]


def asm(rng):
    out = []
    for i in range(rng.choice([1, 2, 2, 2, 3])):
        lbl = rng.choice([".L80001", ".L80001", ".L80002"])
        out.append(rng.choice(["c.eq.s $f0, $f2", "c.eq.s $f0,$f2", "c.eq.s $f4, $f6"]))
        out += ["nop"] * rng.choice([0, 1, 1, 5])
        out.append(rng.choice(["bc1t", "bc1tl", "bc1f"]) + " " + lbl)
        out.append("nop")
    return "\n".join(x + rng.choice(["", " /* 12 */"]) for x in out) + rng.choice(["\n", ""])


def good_asm(rng):
    lbl = rng.choice([".L80001", ".L80002"])
    pair = rng.choice(["c.eq.s $f0, $f2\nnop\nbc1t " + lbl, "c.eq.s $f0,$f2\nbc1tl " + lbl + " /* x */"])
    return pair + "\nnop\n" + pair + "\nnop\n"


def args(rng):
    if rng.random() < .6:
        arm = rng.choice(["a = 1;", "foo(x);", "a = 1; b = 2;", "{ b = 1; }", "goto end;", "return;"])
        arm2 = rng.choice(["a = 2;", "bar(x);", "lbl: a = 3;", "break;"])
        src = (f"void func_80001(void) {{\n    f32 x;\n    if ({rng.choice(CONDS[:2])}) {{\n        {arm}\n    }} else {{\n        {arm2}\n    }}\n"
               f"    {rng.choice(['', 'if (x != 1.0f && z) { a = 1; }'])}\n}}\n")
        return [src, "func_80001", good_asm(rng), rng.choice(["", "", "#define f32 float\n"])]
    name = rng.choice(["func_80001", "func_80001", "other"])
    blocks = []
    for _ in range(rng.randint(1, 3)):
        c = rng.choice(CONDS[:2] if rng.random() < .6 else CONDS)
        a1 = " ".join(rng.choice(ARMS[:3] if rng.random() < .7 else ARMS) for _ in range(rng.randint(1, 2)))
        a2 = rng.choice(ARMS[:3] if rng.random() < .7 else ARMS)
        els = rng.choice(["} else {", "}\n    else\n    {", "}"] if rng.random() < .2 else ["} else {"])
        blocks.append(f"    {rng.choice(['', 'if (z) '])}if ({c}) {{\n        {a1}\n    {els}\n        {a2}\n    }}")
    src = f"void func_80001(void) {{\n    {rng.choice(DECLS)}\n" + "\n".join(blocks) + "\n}\n"
    header = rng.choice(["", "", "typedef volatile float f32;", "#define f32 float\n", "#define branch_else_0 1\n"])
    if rng.random() < .1:
        src = "#define branch_done_0 0\n" + src
    return [src, name, asm(rng) if rng.random() < .9 else common.c_text(rng, 4), header]


FUNCTIONS = {"float_comparisons_shared_arm.variants": args, "float_comparisons_shared_arm.evidence": lambda rng: [asm(rng)]}
