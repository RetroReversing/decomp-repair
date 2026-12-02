"""Generators for arm_result_constant_sink (tests/module_diff.py): an opcode `switch` whose arms set a constant result before their calls."""
import random

VALUES = ["0", "1", "-1", "NULL", "(void *) 0", "0x10", "5U", "- 2", "x"]


def arm(rng, label, v, value):
    stmts = []
    if rng.random() < .85:
        stmts.append(f"{v} = {value};")
    for _ in range(rng.randint(0, 2)):
        stmts.append(rng.choice(["f(1);", "reset(v, 1);", "if (c) { f(); h(); }", f"{v} = 3;", f"h({v});", f"{v} = {v} + 1;", "return;", "continue;",
                                 "goto done;", "goto other;", "L1: g();", "while (c) { break; }", "do { g(); break; } while (0);", "switch (k) { case 1: break; }",
                                 "if (c) { break; }", f"if ({v} == 1) {{ f(); }}", f"{v} = 2;", "{ int z; }", "n++;"]))
    if rng.random() < .15:
        stmts.append(f"{v} = {value};")
    end = rng.choice(["break;"] * 8 + ["return 1;", "", "goto done;"])
    return f"        {label}:\n            " + "\n            ".join(stmts + [end]) + "\n"


def args(rng):
    v = rng.choice(["result", "r", "q"])
    arms = ""
    labels = rng.sample(["case 0", "case 1", "case 2", "case 3", "default"], rng.randint(1, 4))
    shared = rng.choice(VALUES)
    for lab in labels:
        arms += arm(rng, lab, v, shared if rng.random() < .7 else rng.choice(VALUES))
    tail = rng.choice(["", f"    other: {v} = {shared};\n", f"    other:\n    done: {v} = {shared};\n", "    done: g();\n"])
    second = ""
    if rng.random() < .2:
        second = f"    switch (m) {{\n{arm(rng, 'case 5', v, shared)}    }}\n"
    src = f"int f(int op, int c) {{\n    int {v};\n    int x;\n    switch (op) {{\n{arms}    }}\n{second}{tail}    return {v};\n}}\n"
    if rng.random() < .08:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 19 + ["g"])]


def nested_args(rng):
    parts = ["break;", "{", "}", "do {", "} while (0);", "switch (x) {", "for (;;) {", "while (a) {", "if (b) {", "a = 1;", "while (a)", "do", "\n"]
    t = " ".join(rng.choice(parts) for _ in range(rng.randint(1, 8)))
    return [t, rng.randint(0, len(t))]


FUNCTIONS = {"arm_result_constant_sink.variants": args, "arm_result_constant_sink._nested": nested_args}
