"""Generators for mips_arguments (tests/module_diff.py): raw MIPS words around call sites and argument moves."""
import random


def itype(op, rs, rt, imm=0):
    return op << 26 | rs << 21 | rt << 16 | imm & 0xffff


def rtype(rs, rt, rd, funct):
    return rs << 21 | rt << 16 | rd << 11 | funct


def instr(rng):
    k = rng.randrange(14)
    r = lambda: rng.choice([2, 3, 4, 5, 6, 7, 8, 16, 29])
    if k == 0:
        return itype(9, r(), r(), rng.randrange(-8, 64))
    if k == 1:
        return itype(rng.choice([8, 12, 13, 14, 10, 11]), r(), r(), rng.randrange(64))
    if k == 2:
        return itype(rng.choice([35, 32, 36, 33, 37]), r(), r(), rng.randrange(0, 32, 4))
    if k == 3:
        return itype(rng.choice([43, 40, 41]), r(), r(), rng.randrange(0, 32, 4))
    if k == 4:
        return rtype(rng.choice([0, r()]), rng.choice([0, r()]), r(), rng.choice([0x21, 0x25, 0x21, 0x25, 0x23, 0x24, 0xc, 8, 9]))
    if k == 5:
        return itype(15, 0, r(), rng.randrange(64))
    if k == 6:
        return rng.choice([2, 3]) << 26 | rng.randrange(1 << 26)
    if k == 7:
        return itype(rng.choice([4, 5, 1, 6, 7]), r(), r(), rng.randrange(8))
    if k == 8:
        return itype(rng.choice([49, 53, 57, 61]), r(), r(), 0)
    if k == 9:
        return 0
    return itype(9, 29, 29, rng.choice([-32, 32, 0])) if k == 10 else itype(9, r(), r(), 1)


def shift(w, rng):
    """The same word with a register field moved up by one to three argument registers."""
    for field in rng.sample([(16, 31), (21, 31), (11, 31)], 3):
        sh = field[0]
        reg = w >> sh & 31
        if 4 <= reg <= 7 and rng.random() < .9:
            new = min(7, reg + rng.randint(1, 3)) if rng.random() < .9 else rng.choice([2, 3, 4, 5])
            return w & ~(31 << sh) | new << sh
    return w ^ (1 << rng.randrange(32))


def words_to_bytes(ws, big):
    return b"".join((w & 0xffffffff).to_bytes(4, "big" if big else "little") for w in ws)


def constructive(rng):
    """A function with a few argument-register differences of one delta, the shape the module accepts."""
    d = rng.randint(1, 3)
    olds = [rng.randint(4, 7 - d) for _ in range(rng.randint(1, 3))]
    if rng.random() < .5:
        filler = lambda: rng.choice([itype(9, 0, rng.choice([2, 3, 8, 9]), rng.randrange(9)), itype(15, 0, 8, 1), 0, itype(35, 29, 9, 4)])
        left = [filler() for _ in range(rng.randint(0, 3))]
        right = list(left)
        for old in olds:
            if rng.random() < .3:
                x = rtype(old, 0, rng.choice([2, 3, 8]), 0x21)
                y = rtype(old + d, 0, x >> 11 & 31, 0x21)
            elif rng.random() < .4:
                x = rtype(0, old, rng.choice([2, 3, 8]), 0x25)
                y = rtype(0, old + d, x >> 11 & 31, 0x25)
            else:
                op = rng.choice([9, 35, 13, 10])
                x, y = itype(op, old, rng.choice([2, 8, 9]), rng.randrange(8)), None
                y = x & ~(31 << 21) | (old + d) << 21
            left.append(x)
            right.append(y)
            fill = filler()
            left.append(fill)
            right.append(fill)
        return left, right
    pre = [itype(9, 0, 29, 0) for _ in range(rng.randint(0, 3))]
    left, right = list(pre), list(pre)
    for old in olds:
        if rng.random() < .5:
            x = rtype(rng.choice([16, 17, 8]), 0, old, rng.choice([0x21, 0x25]))
            y = x & ~(31 << 11) | (old + d) << 11
        else:
            x = itype(rng.choice([9, 13, 35]), rng.choice([0, 16, 29]), old, rng.randrange(8))
            y = x & ~(31 << 16) | (old + d) << 16
        left.append(x)
        right.append(y)
    jal = 3 << 26 | rng.randrange(1 << 26)
    left += [jal, 0]
    right += [jal, 0]
    return left, right


def evidence(rng):
    if rng.random() < .6:
        l, r = constructive(rng)
        big = rng.random() < .8
        rel = [4 * (len(l) - 2)] if rng.random() < .1 else []
        if rng.random() < .1:
            l, r = r, l
        return [words_to_bytes(l, big), words_to_bytes(r, big), rel, big]
    big = rng.random() < .8
    n = rng.randint(2, 12) if rng.random() < .97 else rng.randint(60, 70)
    shape = rng.random()
    ws = [instr(rng) for _ in range(n)]
    if shape < .5:  # a wrapper: argument setup around a single call
        c = rng.randrange(max(1, n - 1))
        ws[c] = 3 << 26 | rng.randrange(1 << 26)
        ws[min(n - 1, c + 1)] = 0 if rng.random() < .3 else ws[min(n - 1, c + 1)]
        ws = [w if (w >> 26) not in (2, 3) or k == c else 0 for k, w in enumerate(ws)]
        ws = [w if w >> 26 not in (1, 4, 5, 6, 7) or rng.random() < .1 else 0 for w in ws]
    t = list(ws)
    for _ in range(rng.choice([1, 1, 1, 2, 3, 5])):
        k = rng.randrange(n)
        # prefer positions near the call
        t[k] = shift(t[k], rng)
        if rng.random() < .5:  # reuse the same register delta for a second site
            k2 = rng.randrange(n)
            t[k2] = shift(ws[k2], rng)
    cand, tgt = (ws, t) if rng.random() < .85 else (t, ws)
    if rng.random() < .02:
        tgt = tgt[:-1]
    c, g = words_to_bytes(cand, big), words_to_bytes(tgt, big)
    if rng.random() < .01:
        c += b"\0"
    if rng.random() < .01:
        c = b""
    relocated = [4 * rng.randrange(n) for _ in range(rng.choice([0, 0, 1, 2]))]
    return [c, g, relocated, big]


FUNCTIONS = {"mips_arguments.evidence": evidence}
