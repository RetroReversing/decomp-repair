"""Generators for shared_exit_guard_return (tests/module_diff.py): `if (C) { ...; goto L; } goto L;` with `L: return V;`."""


def one(rng, label):
    cond = rng.choice(["a->type != NONE", "x == 3", "!p", "a < b", "a && b", "f(x) >= 2", "(a)"])
    ind = rng.choice(["    ", "", "\t", "  x; "])
    body = rng.choice(["foo(a);", "x = 1;\n        y = 2;", "s32 t = 1;", "u8 *q;", "return_it = 1;", ""])
    last = label if rng.random() < .85 else "other"
    after = label if rng.random() < .9 else "block_9"
    gap = rng.choice(["\n", " ", "\n    "])
    return f"{ind}if ({cond}) {{\n        {body}\n        goto {last};\n    }}{gap}goto {after};\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["g::h"])
    label = rng.choice(["block_17", "end", "L1"])
    n = rng.randint(1, 4)
    body = "".join(one(rng, label) for _ in range(n))
    value = rng.choice(["NULL", "0", "-1", "x", "1 + 2", "0x10"])
    mid = rng.choice(["", f"{label}:\n    ", "other:\n    ", "default:\n    ", f"{label}: ;\n    "])
    tail = f"{label}:\n    {mid}return {value};\n" if rng.random() < .9 else f"{label}:\n    x = 1;\n"
    head = rng.choice(["", "s32 a;\n    ", "#if 1\n"])
    src = f"void {name}(void) {{\n    {head}{body}{tail}}}\n"
    return [src, name if rng.random() < .95 else "zz"]


FUNCTIONS = {"shared_exit_guard_return.variants": args}
