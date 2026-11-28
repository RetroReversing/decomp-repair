"""Generators for tail_run_into_arms (tests/module_diff.py): an if/else chain, plain statements, `break;` in a switch case."""


def arm(rng, ind, cond):
    body = "\n".join(f"{ind}        {rng.choice(['play(arg, bank);', 'cur = arg;', 'x += 1;', 'return 1;', 'break;', 'goto out;'])}"
                     for _ in range(rng.randint(0, 3)))
    return f"{{\n{body}\n{ind}    }}" if body else "{\n" + ind + "    }"


def source(rng):
    ind = rng.choice(["    ", "  "])
    chain = f"if (arg == cur) {arm(rng, ind, 0)} else "
    if rng.random() < .3:
        chain += f"if (arg > 3) {arm(rng, ind, 0)} else "
    chain = chain.rstrip() if False else chain
    chain += arm(rng, ind, 0)
    if rng.random() < .1:
        chain = f"if (arg == cur) {arm(rng, ind, 0)}"
    run = "\n".join(f"{ind}    {rng.choice(['handle = start(bank);', 'setvol(handle, vol);', 'y = 3;', 'z++;', 'if (q) { r = 1; }', 'return;'])}"
                    for _ in range(rng.randint(0, 5)))
    joiner = "" if rng.random() > .1 else " x = 1;"
    return (f"void f(s32 arg) {{\n{ind}switch (arg) {{\n{ind}case 1:\n{ind}    {chain}{joiner}\n"
            + (run + "\n" if run else "") + f"{ind}    break;\n{ind}}}\n}}\n")


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"tail_run_into_arms.variants": args}
