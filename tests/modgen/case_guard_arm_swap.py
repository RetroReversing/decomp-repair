"""Generators for case_guard_arm_swap (tests/module_diff.py): a switch case's early-exit guard followed by a rest that also leaves."""


def exit_stmt(rng):
    return rng.choice(["return;", "return;", "break;", "continue;", "goto done;", "return 1;", "x = 1;"])


def case_text(rng, label):
    cond = rng.choice(["p->a >= p->b", "n >= p->hold", "x", "!x", "a == b", "a != b", "f(1)", "a < b && c", "x = 1", "(a) < (b)"])
    arm = rng.choice(["p->x = 1;", "p->phase = next;", "g();", "s32 t = 1;\n            p->x = t;"])
    inner_exit = exit_stmt(rng)
    rest = rng.choice(["p->y = 2;", "p->level = p->top + (s32) (p->rate * n);", "int w;\n        w = 1;", ""])
    rest_exit = exit_stmt(rng)
    guard = f"        if ({cond}) {{\n            {arm}\n            {inner_exit}\n        }}"
    if rng.random() < .15:
        guard = f"        if ({cond}) {{\n            {arm}\n    case {label + 10}:\n            {inner_exit}\n        }}"
    tail = f"        {rest}\n        {rest_exit}" if rest else f"        {rest_exit}"
    if rng.random() < .1:
        tail = "        else { z = 1; }\n" + tail
    if rng.random() < .15:
        guard = "        {\n            { " + guard.strip() + " } p->w = p->c;\n        }"
    if rng.random() < .1:
        tail = "        {\n    " + tail.replace("\n", "\n    ") + "\n        }"
    return f"    case {label}:\n{guard}\n{tail}"


def args(rng):
    cases = "\n".join(case_text(rng, 1 + 2 * i) for i in range(rng.randint(1, 3)))
    header = rng.choice(["switch (k) {", "switch (k) {", "switch (k)\n    {", "while (1) {", "if (k) {"])
    extra = rng.choice(["", "    default:\n        break;\n"])
    src = f"void f(Rec *p, s32 k) {{\n    {header}\n{cases}\n{extra}    }}\n    p->z = 0;\n}}\n"
    if rng.random() < .05:
        src = src.replace("{", "{ #x\n", 1)
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"case_guard_arm_swap.variants": args}
