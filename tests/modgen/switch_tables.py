"""Generators for switch_tables: a `switch` with case groups, jump tables read from the target, `#define` case names."""
import random

from . import common

CHARS = ["'A'", "'z'", "'\\n'", "'\\\\'", "'\\''", "'\\0'", "'\\x'", "'\\q'", "'\\7'", "' '"]


def number(rng, v, hexed):
    return f"0x{v:X}" if hexed and v >= 0 else str(v)


def switch_source(rng, with_decl=False, plain=False):
    """Returns (source, case values used, hexed)."""
    n_arms = rng.randint(2, 6)
    plain = plain
    hexed = rng.random() < .3
    pool = list(range(rng.randint(-1, 3), 14))
    rng.shuffle(pool)
    out = ["int f(int x) {", "    int r;" if rng.random() < .5 else "    r = 0;", "    switch (x - 1) {"]
    used = []
    for arm in range(n_arms):
        labels = []
        for _ in range(1 if plain else rng.choice([1, 1, 1, 2, 3])):
            if not pool:
                break
            v = pool.pop()
            used.append(v)
            labels.append(f"case {number(rng, v, hexed)}:")
        if rng.random() < .1 and used and not plain:
            labels.append(f"case {rng.choice(CHARS)}:")
        if arm == n_arms - 1 and rng.random() < .6:
            labels.append("default:")
        if not labels:
            continue
        body = rng.choice(["        r = 1;\n        break;", "        break;", "        return 3;", "        r = 5;\n        return r;"]) if plain else rng.choice(["        r = 1;\n        break;", "        r = g(2);\n        return r;", "        break;", "        return 3;",
                           "        r = 4;", "        if (r) {\n            r = 2;\n        }\n        break;", "        goto done;",
                           "        { int t = 1; r = t; }\n        break;"])
        if with_decl and rng.random() < .1:
            body = "        int t = 3;\n" + body
        out.append("    " + " ".join(labels) + "\n" + body)
    out.append("    }")
    out.append("done:" if rng.random() < .6 else "end:")
    out.append("    return r;")
    out.append("}")
    return "\n".join(out), used, hexed


def table_for(rng, used):
    lo = min(used) if used and rng.random() < .8 else rng.choice([0, 1, 2])
    size = rng.randint(2, 16)
    k = rng.randint(1, 5)
    addrs = [rng.choice([0x100, 0x120, 0x140, 0x160, 0x180, 0x1A0, 0x1C0]) for _ in range(k)]
    return [lo, [rng.choice(addrs) if rng.random() < .8 else addrs[0] for _ in range(size)]]


def tables(rng, used):
    return [table_for(rng, used) for _ in range(rng.choice([0, 1, 1, 1, 2]))]


def good_table(rng, used):
    """A table that covers the used values and gives each arm a distinct entry."""
    lo = min(used)
    hi = max(used)
    dests = [0x100] * (hi - lo + 1 + rng.randint(0, 2))
    palette = [0x120, 0x140, 0x160, 0x180, 0x1A0, 0x1C0, 0x1E0, 0x200]
    rng.shuffle(palette)
    for i in range(len(dests)):
        if rng.random() < .3:
            dests[i] = rng.choice(palette)
    for v in used:
        dests[v - lo] = palette[rng.randrange(min(len(palette), 4))] if rng.random() < .85 else 0x100
    return [lo, dests]


def sw(rng):
    s, used, _ = switch_source(rng, True)
    return s, used


def fn(rng):
    return rng.choice(["f"] * 9 + ["z"])


def variants(rng):
    s, used = sw(rng)
    ts = [good_table(rng, used)] if used and rng.random() < .75 else tables(rng, used)
    return [s, fn(rng), ts]


def gap(rng):
    s, used = sw(rng)
    ts = [good_table(rng, used)] if used and rng.random() < .75 else tables(rng, used)
    return [s, fn(rng), ts]


def labels(rng):
    s, used = sw(rng)
    ts = [good_table(rng, used)] if used and rng.random() < .75 else tables(rng, used)
    return [s, fn(rng), ts]


def relabeled(rng):
    s, used, _ = switch_source(rng, plain=True)
    if not used:
        return [s, "f", 0, [0, 1], [0, 1], 0]
    low = min(used)
    size = max(used) - low + 1 + rng.randint(0, 3)
    default = 0x100
    compiled = [default] * size
    addrs = rng.sample([0x300, 0x320, 0x340, 0x360, 0x380, 0x3A0, 0x3C0], len(used))
    for v, a in zip(used, addrs):
        compiled[v - low] = a
    target = list(compiled)
    for i in range(size):
        r = rng.random()
        if r < .3:
            target[i] = default
        elif r < .6:
            target[i] = rng.choice(addrs)
    if rng.random() < .1:
        target[rng.randrange(size)] = rng.choice([0x120, default])
    return [s, fn(rng), low, compiled, target, default if rng.random() < .95 else 0x999]


def hints(rng):
    s, used, hexed = switch_source(rng)
    names = ["FOO", "BAR", "(3)", " 5 ", "0x10", "MAX", "'a'", "-2", "(( 4 ))", "BAZ"]
    for _ in range(rng.randint(0, 2)):
        s = s.replace(f"case {rng.choice(['1', '2', '3', '0x1', '4'])}:", f"case {rng.choice(names)}:", 1)
    header = "\n".join(rng.choice(["#define FOO 1", "#define BAR 0x2", "#define BAZ 3", "  #define MAX 5 // five", "#define X 7"] if rng.random() > .02 else ["#define X 07"])
                       for _ in range(rng.randint(0, 3))) if rng.random() < .8 else ""
    ts = [good_table(rng, used)] if used and rng.random() < .7 else tables(rng, used)
    return [s, fn(rng), ts, header]


def value(rng):
    return [rng.choice(CHARS + ["0x1F", "-0x10", "-5", "12", "007", "0X0", "-1", "0", "0xFF"])]


FUNCTIONS = {
    "switch_tables.variants": variants,
    "switch_tables.gap_variants": gap,
    "switch_tables.label_variants": labels,
    "switch_tables.relabeled": relabeled,
    "switch_tables.hints": hints,
    "switch_tables.value": value,
}
