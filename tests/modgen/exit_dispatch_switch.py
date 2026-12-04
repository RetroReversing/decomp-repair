"""Generators for exit_dispatch_switch: an endless loop (or void function) of `if (v == K) {...; continue;}` guards ending in `if (v != K2) continue;`."""


def fn(rng):
    exit_word = rng.choice(["continue"] * 4 + ["return"])
    v = rng.choice(["kind", "k"])
    n = rng.randint(1, 3)
    consts = rng.sample(["1", "2", "3", "0x10", "7", "4"], n + 1)
    body = []
    head_label = rng.random() < .6 and exit_word == "continue"
    if head_label:
        body.append("loop_2:")
    body.append("        recv(&queue, &msg, 1);")
    body.append(f"        {v} = msg->kind;")
    arms = []
    for i in range(n):
        inner = rng.choice([f"        start(pad);", f"        if (start(pad) == 0) {{\n            x = {i};\n        }}", "        x = 1;", "        break;", "        lbl:"])
        if rng.random() < .93 and inner.strip() != "break;" and not inner.strip().startswith("lbl"):
            pass
        arms.append(f"        if ({v} == {consts[i]}) {{\n{inner}\n            {exit_word};\n        }}")
    stage = rng.choice(["", "", "        slot = channel * 0x68;", "        slot = x;", "        slot = foo(x);", "        y = 2;"])
    other = rng.random() < .8
    unequal = rng.choice([
        f"        do {{ if ({v} != {consts[n]}) {{ goto loop_2; }} }} while (0);" if head_label else f"        if ({v} != {consts[n]}) {{ {exit_word}; }}",
        f"        if ({v} != {consts[n]}) {{\n            {exit_word};\n        }}",
        f"        if ({v} != {consts[n]}) {exit_word};" if False else f"        if ({v} != {consts[n]}) {{ {exit_word}; }}",
        f"        if (other != {consts[n]}) {{ {exit_word}; }}",
    ]) if other else ""
    parts = body + arms[:1] + ([stage] if stage and rng.random() < .5 else []) + arms[1:] + ([stage] if stage else []) + ([unequal] if unequal else [])
    rest = rng.choice([f"        if (stop(pad + slot) != 0) {{\n            {exit_word};\n        }}", "        state[channel] = 0;", "        x = 3;"])
    tail = [rest, f"        {exit_word};"] + (["        break;"] if exit_word == "continue" and rng.random() < .6 else [])
    inner = "\n".join(parts + tail)
    if exit_word == "continue":
        return f"void f(void) {{\n    s32 {v};\n    s32 slot;\n    for (;;) {{\n{inner}\n    }}\n}}\n"
    return f"void f(void) {{\n    s32 {v};\n    s32 slot;\n{inner}\n}}\n"


def args(rng):
    src = fn(rng)
    if rng.random() < .1:
        src = src.replace("for (;;)", "while (1)")
    if rng.random() < .05:
        src = src.replace("void f", "int f")
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"exit_dispatch_switch.variants": args}
