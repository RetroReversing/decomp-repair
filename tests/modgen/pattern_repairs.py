"""Generators for pattern_repairs (tests/module_diff.py): if/else ladders with gotos, narrow stores, hoistable call arguments,
debug-line shapes; bracket text for close; comparisons for negate."""
import random

from . import common

CONDS = ["a < b", "x == 0", "p->flag != 3", "a >= 4", "!(a <= b)", "!(f(x) > 2)", "a && b", "a < b || c", "x = 1", "(a < b)",
         "f(a, b) == 1", "a->b > c", "x ? y : z", "!(a)", "a << 2 > b", "a < b < c", "!()", "x", "a == (b < c)", "  !  (a < b)  "]
OPS = ["==", "!=", "<", ">", "<=", ">="]


def stmts(rng, n=2):
    return " ".join(rng.choice(["x = 1;", "y = f(x);", "z += 2;", "func_80001000(a);", "q->v = w;", "g = h;"]) for _ in range(n))


def goto_arm(rng, label):
    return f"{stmts(rng, rng.randint(0, 2))} goto {label};"


def ifelse(rng, label, depth=0):
    cond = rng.choice(CONDS) if rng.random() < .8 else f"{rng.choice(['a', 'x', 'f(1)'])} {rng.choice(OPS)} {rng.choice(['b', '0', '2'])}"
    arm1 = goto_arm(rng, label) if rng.random() < .5 else stmts(rng)
    arm2 = stmts(rng)
    if depth < 2 and rng.random() < .35:
        arm2 += " " + ifelse(rng, label, depth + 1)
    if rng.random() < .15:
        return f"if ({cond}) {{ {arm1} }} else if (y) {{ {arm2} }}"
    return f"if ({cond}) {{ {arm1} }} else {{ {arm2} }}"


def function(rng):
    label = rng.choice(["L1", "done", "out"])
    parts = []
    if rng.random() < .5:
        parts.append(rng.choice(["u8 t;", "u16 lo;", "int k;", "s32 *p;", "unsigned char c;"]))
    for _ in range(rng.randint(1, 3)):
        r = rng.random()
        if r < .45:
            parts.append(ifelse(rng, label))
        elif r < .55:
            parts.append(rng.choice(["while (a) { if (b) { goto " + label + "; } else { x = 2; } }", "for (i = 0; i < 4; i++) { if (a) { x = 1; goto " + label + "; } else { y = 2; } }", "switch (a) { case 1: if (b) { goto " + label + "; } else { x = 1; } }"]))
        elif r < .65:
            ty = rng.choice(["u8", "s16", "unsigned char", "unsigned  short", "s32", "u16"])
            rhs = rng.choice(["x + 1", f"({ty}) y", f"({ty})  g(2)", "a & 0xFF", "*q"])
            parts.append(f"*({ty} *)p = {rhs};")
        elif r < .8:
            ty = rng.choice(["u8", "s16", "int", "void *", "unsigned char", "unsigned  short", "char"])
            arg = rng.choice([f"*({ty} *)p", f"*({ty} *) (p + 4)", "*(u8 *)q, 3", f"*({ty} *)p + f(1)", f"*({ty} *)p++"])
            decl = rng.choice([f"{ty} loc;", ""]) if rng.random() < .6 else ""
            use = f"loc = 1;" if decl else ""
            parts.append(f"{decl} {use} a = b; target({arg}); loc = 2;")
        elif r < .9:
            parts.append(rng.choice([f"n = {rng.choice(['0x10', '5', '12'])};\n    *(s32 *)p * n;", "i = 4;\n    foo = bar * i;\n    i = 5;", f"x = 1;\n    y = 2;\n", "a = b;\n    c = d;\n    e = 5;"]))
        else:
            parts.append(common.c_text(rng, 6))
    body = "\n    ".join(parts)
    if label and rng.random() < .8:
        body += f"\n    {label}:\n    return;"
    if rng.random() < .3:
        body = body.replace("; ", ";\n    ").replace("} else", "}\n    else")
    extra = rng.choice(["", "", "", "#define K 1\n", "/* if (a) { x; } else { y; } */\n"])
    if rng.random() < .08:
        body += "\n#if 1\n#endif"
    return f"{extra}void f(int a) {{\n    {body}\n}}\n"


def variants(rng):
    return [function(rng), rng.choice(["f"] * 19 + ["g"]), rng.random() < .5]


def close(rng):
    t = common.c_text(rng, 14)
    left, right = rng.choice([("(", ")"), ("{", "}"), ("[", "]"), ("(", ")"), ("<", ">")])
    t = t.replace("a", left, 3).replace("b", right, 3)
    return [t, rng.randint(0, len(t) + 2), left, right]


def negate(rng):
    if rng.random() < .8:
        return [rng.choice(CONDS)]
    return [common.c_text(rng, 8)]


def redundant_jump(rng):
    label = rng.choice(["L1", "end"])
    pre = rng.choice(["if (a) { ", "while (c) { ", "else { ", "if (a) { x; } else { ", "if (a)\n  { ", "{ ", "for (;;) { if (q) { "])
    arm = f"{stmts(rng, 1)} goto {label}; }}"
    mid = rng.choice(["", " }", " } }", "\n}\n", " } else { y; }", "x;"]) 
    body = pre + arm + mid + rng.choice(["", " ", "\n"]) + rng.choice([f"{label}:", f"{label} :", f"{label}x:", "return;"]) + " " + rng.choice([f"goto {label};", "", "}"])
    start = body.find(arm) if arm in body else 0
    end = start + len(arm)
    branch_end = end + rng.choice([0, 0, 0, 1, 2]) 
    if rng.random() < .1:
        start += rng.randint(0, 3)
    return [body, start, end, min(branch_end, len(body) + 1)]


def whole(rng):
    return [rng.choice(["(a)", "(a)(b)", "((a))", "()", "(", ")", "a", "", "(a) ", "(()"]) + common.c_text(rng, 1)]


FUNCTIONS = {
    "pattern_repairs.variants": variants,
    "pattern_repairs.close": close,
    "pattern_repairs.negate": negate,
    "pattern_repairs.redundant_jump": redundant_jump,
    "pattern_repairs._whole_group": whole,
}
