"""Generators for switch_weight_ladder (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80001234", "dispatch"]


def source(rng, name):
    if rng.random() < 0.06:
        return common.c_text(rng, 20)
    pre = rng.choice(["", "/* é */\n", "INCLUDE_ASM(\"asm/foo\", other);\n"])
    outer_loop = rng.random() < 0.25
    n_switches = rng.choice([1, 1, 2, 11] if not outer_loop else [1])
    disq = rng.choice(["", "", "", "", "    goto out;\n", "    asm(\"nop\");\n", "    __asm__(\"nop\");\n",
                       "    setjmp(env);\n", "    longjmp(env, 1);\n", "#if 1\n", "   #define X 1\n"])
    blocks = []
    for idx in range(n_switches):
        case_body = rng.choice([
            "call(1); break;",
            "call(1); /* é */ break;",
            "continue;",
        ] * 2 + ["call(1); break;"])
        inner = ""
        if idx == 0 and rng.random() < 0.2:
            inner = "    case 3:\n        switch (sub) {\n        case 0: break;\n        }\n        break;\n"
        cond = rng.choice(["key", "(key + 1)"])
        brace = rng.choice([" {", "\n{"])
        if rng.random() < 0.08:
            blocks.append(f"    switch ({cond});\n")
        elif rng.random() < 0.06:
            blocks.append(f"    switch ({cond}{brace}\n    case 1: break;\n")
        else:
            sw = (f"    switch ({cond}){brace}\n"
                  f"    case 1: {case_body}\n"
                  f"    case 2: /* \"switch (x)\" */ call(2); break;\n"
                  f"{inner}"
                  f"    default: break;\n"
                  f"    }}")
            if outer_loop:
                sw = f"    for (i = 0; i < 4; i++) {{\n        if (skip) continue;\n{sw}\n    }}"
            blocks.append(sw)
    tail = "\n    out: return;\n" if "goto out" in disq else "\n    done();\n"
    return f"{pre}void {name}(int key) {{\n{disq}" + "\n".join(blocks) + f"{tail}}}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"switch_weight_ladder.variants": args}
