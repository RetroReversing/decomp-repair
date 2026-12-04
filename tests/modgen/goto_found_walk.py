"""Generators for goto_found_walk (tests/module_diff.py): m2c's list search with the found node's work in the else arm."""
from . import common


def source(rng, name):
    ret = rng.choice(["void", "void", "void", "s32", "void *", "static void"])
    key = rng.choice(["KEY(p)", "p->key", "p->kind"])
    val = rng.choice(["3", "0x10", "id"])
    op1, op2 = rng.choice([("!=", "=="), ("!=", "=="), ("==", "!="), ("!=", "!="), ("<", ">")])
    nxt = rng.choice(["p = NEXT(p);", "p = p->next;", "q = p;\n        p = NEXT(q);", "p = NEXT(p);\n        n++;", "f(p);"])
    nil = rng.choice(["NULL", "NULL", "0", "q"])
    lbl1 = rng.choice(["loop_58", "loop_58", "again"])
    lbl2 = rng.choice(["block_60", "block_60", "found"])
    j1 = rng.choice([f"goto {lbl2};", f"goto {lbl2};", "return;", "goto other;"])
    j2 = rng.choice([f"goto {lbl1};", f"goto {lbl1};", "continue;"])
    work = rng.choice(["WORK(p);", "WORK(p);\n        q = 1;", "x: WORK(p);", "switch (a) { case 1: break; }", ""])
    extra = rng.choice(["", "", "", f"\n    goto {lbl1};", "\n    return;", "\n    after();", "\n    if (a) { b(); }"])
    pre = rng.choice(["", "", "    s32 n;\n", "    while (1) { }\n"])
    tail = rng.choice(["", "", "\n    done();"])
    if rng.random() < .75:  # the shape the repair rewrites; the rest keeps the near misses
        op1, op2 = rng.choice([("!=", "=="), ("==", "!=")])
        nxt, nil, j1, j2 = rng.choice(["p = NEXT(p);", "p = p->next;", "q = p;\n        p = NEXT(q);"]), rng.choice(["NULL", "0"]), f"goto {lbl2};", f"goto {lbl1};"
        work, extra = rng.choice(["WORK(p);", "WORK(p);\n        q = 1;", "WORK(p);"]), rng.choice(["", "", "", "\n    after();"])
    inner_if = f"if (p != {nil}) {{\n            if ({key} {op2} {val}) {{\n                {j1}\n            }}\n            {j2}\n        }}"
    s = (f"{ret} {name}(s32 a) {{\n{pre}    if ({key} {op1} {val}) {{\n    {lbl1}:\n        {nxt}\n        {inner_if}\n"
         f"    }} else {{\n    {lbl2}:\n        {work}\n    }}{extra}{tail}\n}}\n")
    if rng.random() < .1:
        s = s.replace("else", "else if (z)", 1)
    return s


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    src = source(rng, name if rng.random() < .96 else "other")
    if rng.random() < .15:
        src = src.replace(" ", "  ", rng.randint(1, 3))
    return [src, name]


FUNCTIONS = {"goto_found_walk.variants": args}
