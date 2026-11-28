"""Generators for mips_literals (tests/module_diff.py). The real function takes bytes, so the generator carries `.python`."""
from decomprepair import mips_literals as real


def python_changes(left, right, relocated, big):
    return real.changes(bytes(left), bytes(right), set(relocated), big)


IMM_OPS = [8, 9, 10, 11, 12, 13, 14, 32, 33, 35, 36, 37, 40, 41, 43]
OTHER_OPS = [4, 5, 15, 2, 3, 49, 0]


def pair(rng):
    """One word and what the other build has instead: a changed immediate, a changed shift amount, an equal word, or noise."""
    kind = rng.random()
    if kind < .35:
        op = rng.choice(IMM_OPS if rng.random() < .9 else OTHER_OPS)
        head = (op << 26) | (rng.randrange(32) << 21) | (rng.randrange(32) << 16)
        lim = rng.choice([100, 32768, 65536])
        return head | rng.randrange(lim), head | rng.choice([rng.randrange(lim), 0x10, 0x20, 0x20])
    if kind < .6:
        rest = (rng.randrange(32) << 16) | (rng.randrange(32) << 11)
        f = rng.choice([0, 2, 3, 0, 2, 8, 33])
        rs = rng.choice([0, 0, 0, 5]) << 21
        base = rs | rest | f
        return base | rng.choice([0, 4, 5]) << 6, base | rng.choice([0, 4, 5, 8]) << 6 | (rng.choice([0, 0, 0, 1 << 11]))
    if kind < .85:
        w = rng.getrandbits(32)
        return w, w
    return rng.getrandbits(32), rng.getrandbits(32)


def changes(rng):
    big = rng.random() < .7
    n = rng.choice([0, 1, 1, 2, 2, 3, 4, 5])
    pairs = [pair(rng) for _ in range(n)]
    if rng.random() < .4 and pairs:  # repeat a change, as a repeated constant in the source would
        pairs.append(rng.choice(pairs))
    order = "big" if big else "little"
    left = [b for x, _ in pairs for b in x.to_bytes(4, order)]
    right = [b for _, y in pairs for b in y.to_bytes(4, order)]
    if rng.random() < .05:
        right = right[:-rng.randint(1, 3)] if right else [1]
    if rng.random() < .03:
        left = left + [0]
    relocated = [rng.randrange(0, 4 * max(n, 1), 4) for _ in range(rng.choice([0, 0, 1]))]
    return [left, right, relocated, big]


changes.python = python_changes
FUNCTIONS = {"mips_literals.changes": changes}
