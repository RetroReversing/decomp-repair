"""Generators for goto_arm_tail_inline (tests/module_diff.py): switch state machines whose arms jump into another arm's tail
(`else { goto L; }` / `else { L: stmts }`), the arm-level label shared by `break;` arms, the label that falls into an arm that only leaves,
chains of two shared tails, and the shapes that must be refused (jumps inside the run, braces, loops, labels outside a switch)."""
NAME = "func_80001234"


def run(rng):
    return rng.choice(["done = 0;", "done = 0; cnt++;", "g(v);", "link(voice, v); r = 0;", "D = v;", "x = y + 1;", "flag = 1;"])


def tail_arms(rng, label):
    arms = []
    for n in range(rng.randint(1, 3)):
        jump = rng.choice([f"else {{ goto {label}; }}", f"else {{\n            goto {label};\n        }}", f"else goto {label};",
                           f"else if (q) {{ goto {label}; }} else {{ y(); }}"])
        arms.append(f"    case {n + 2}:\n        a{n}();\n        if (x{n}) {{ y(); }} {jump}\n        break;\n")
    return arms


def tail_switch(rng):
    label = rng.choice(["block_75", "L", "block_9"])
    arms = tail_arms(rng, label)
    owner = f"    case 1:\n        h();\n        if (z) {{ y(); }} else {{\n        {label}:\n        {run(rng)}\n        }}\n        break;\n"
    if rng.random() < .15:
        owner = owner.replace("        break;\n", "        w();\n        break;\n")
    if rng.random() < .1:
        owner = owner.replace("else {", "else { goto top; ")
    arms.insert(rng.randint(0, len(arms)), owner)
    if rng.random() < .3:
        arms.append("    default:\n        break;\n")
    return "".join(arms)


def exit_switch(rng):
    label = "block_35"
    first = f"    case 0x32:\n        f(); v = 0x33;\n    {label}:\n        {rng.choice(['D = v;', 'D = v; E = 1;', 'D = v; goto top;'])}\n    default:\n        {rng.choice(['return;', 'break;', 'return 1;', 'g();'])}\n"
    other = "".join(f"    case {0x28 + n}:\n        g(); v = {0x29 + n};\n        {'goto ' + label + ';' if rng.random() < .85 else 'break;'}\n" for n in range(rng.randint(1, 3)))
    return first + other


def arm_switch(rng):
    label = "block_144"
    first = f"    case 0x36:\n        v = g;\n    {label}:\n        {rng.choice(['link(voice, v); r = 0; break;', 'link(voice, v); break;', 'link(v); if (z) break; r = 0; break;', 'f(); { r = 0; } break;'])}\n"
    other = "".join(f"    case {0x37 + n}:\n        v = w & 0xFF;\n        {'goto ' + label + ';' if rng.random() < .85 else 'break;'}\n" for n in range(rng.randint(1, 3)))
    if rng.random() < .15:
        other += f"    case 0x40:\n        while (1) {{\n            goto {label};\n        }}\n"
    return first + other


def chain_switch(rng):
    first = "    case 1:\n        if (z) { y(); } else {\n        L1:\n        s = 2; goto L2;\n        }\n        break;\n"
    second = "    case 2:\n        if (z) { y(); } else {\n        L2:\n        done = 0;\n        }\n        break;\n"
    third = "    case 3:\n        if (z) { y(); } else { goto L1; }\n        break;\n"
    return first + second + third


def variants(rng):
    body = rng.choice([tail_switch, tail_switch, exit_switch, arm_switch, chain_switch])(rng)
    pre = rng.choice(["", "    top:\n", ""])
    src = f"void {NAME}(int s, int *p) {{\n    int v, done, D, E, r;\n{pre}    switch (s) {{\n{body}    }}\n}}\n"
    if rng.random() < .1:
        src = src.replace("switch (s)", "while (s)")
    return [src, NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"goto_arm_tail_inline.variants": variants}
