"""Generators for switch_goto_tail_arms (tests/module_diff.py): a `switch` whose arms goto labels after it, in plain and do-while fences."""
from modgen.common import c_text


def arm(rng, label, targets):
    t = rng.choice(targets) if targets else None
    stmts = rng.choice(["a = 0xA;", "v = look(0x2E2);", "a = 0x2E4;", "v = look(0x2E3);", "x = 1; a = 2;", "w = f(1) & 0xFF;", "v = (g(1) & 0xFF);", "k = a + 1;", ""])
    jump = f"goto {t};" if t and rng.random() < .93 else rng.choice(["break;", "return;", "goto elsewhere;"])
    return f"        {label}: {stmts} {jump}\n"


def args(rng):
    labels = ["lookup", "format", "emit"]
    targets = labels[:rng.randint(1, 3)]
    arms = "".join(arm(rng, lab, targets) for lab in rng.sample(["case 0", "case 1", "case 2", "default", "case 3"], rng.randint(1, 4)))
    tail = {
        "lookup": rng.choice(["    lookup: v = look(a) & 0xFF;\n", "    lookup: v = look(a);\n", "    lookup: w = g(a, 1);\n"]),
        "format": rng.choice(["    format: show(gTarget, v);\n", "    format: if (v) { show(1, v); } else { hide(v); }\n", "    format:\n    show(w, v);\n"]),
        "emit": rng.choice(["    emit: done(v, w);\n", "    emit: { done(1); }\n"]),
    }
    run = "".join(tail[t] for t in rng.sample(targets, len(targets)) if rng.random() < .93)
    after = rng.choice(["    gDone = 1;\n    finish();\n", "    unrelated();\n", "    if (v) { finish(); }\n", "    x = v + w;\n", ""])
    if rng.random() < .12:
        after = "    if (gX) goto lookup;\n" + after
    pre = rng.choice(["", "    s32 a;\n    s32 v;\n", "    x = 0;\n"])
    inner = f"    switch (gFlag) {{\n{arms}    }}\n{run}{after}"
    if rng.random() < .25:
        inner = "    do {\n" + inner + "    } while (0);\n"
    if rng.random() < .1:
        inner = inner.replace("switch (gFlag) {", "if (c) { switch (gFlag) {", 1).replace("    }\n", "    } }\n", 1)
    src = f"void pause(void)\n{{\n{pre}{inner}}}\n"
    if rng.random() < .06:
        src = src.replace("switch (gFlag) {", "switch (gFlag)", 1)
    return [src, rng.choice(["pause"] * 19 + ["other"])]


def inline_args(rng):
    parts = ["case 0:", "default:", "a = 1;", "v = look(a);", "x = g(1, 2);", "show(x);", "y = x + 1;", "break;", "w = a & 3;", "use(w, a);", "x = 2;", "q = &x;"]
    return [" ".join(rng.choice(parts) for _ in range(rng.randint(1, 7)))]


FUNCTIONS = {"switch_goto_tail_arms.variants": args, "switch_goto_tail_arms._inline_arm": inline_args}
