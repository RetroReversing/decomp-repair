"""Generators for shared_return_hoist (tests/module_diff.py): m2c's `if (C) { B; goto L; } goto L; ... L: return K;` shape."""


def cond(rng):
    return rng.choice(["a != b", "a == b", "x < 3", "p->n != q->m", "foo(a)", "a != b && c", "arr[1] == 2", "a ==b"])


def arm(rng, label, ind):
    body = "\n".join(f"{ind}    {rng.choice(['x = 1;', 'y += 2;', 'foo(x);', 'p->a = x;'])}" for _ in range(rng.randint(0, 3)))
    last = f"{ind}    goto {label};" if rng.random() < .92 else f"{ind}    x = 2;"
    gap = rng.choice(["\n", " ", "\n\n"])
    tail = f"goto {label};" if rng.random() < .93 else "goto other;"
    head = f"{ind}if ({cond(rng)}) {{\n" + (body + "\n" if body else "") + last + f"\n{ind}}}"
    return head + gap + ind + tail


def source(rng):
    label = rng.choice(["block_9", "L"])
    ind = rng.choice(["    ", "  ", ""])
    arms = "\n".join(arm(rng, label, ind) for _ in range(rng.randint(1, 3)))
    ret = rng.choice(["0", "1", "-1", "0.0f", "x"])
    end = f"{label}:\n{ind}return {ret};" if rng.random() < .95 else f"{label}:\n{ind}x = 1;"
    return f"s32 f(s32 a, s32 b) {{\n{ind}s32 x;\n{arms}\n{end}\n}}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"shared_return_hoist.variants": args}
