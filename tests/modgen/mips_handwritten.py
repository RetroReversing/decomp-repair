"""Generators for mips_handwritten (tests/module_diff.py): instruction word lists of compiled-looking and hand-written code."""


def r(rs, rt, rd, funct, sa=0):
    return (rs << 21) | (rt << 16) | (rd << 11) | (sa << 6) | funct


def i(op, rs, rt, imm):
    return (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)


def word(rng, pool):
    k = rng.random()
    a, b, c = (rng.choice(pool) for _ in range(3))
    if k < .2:
        return i(0x09, a, b, rng.randint(-8, 8))        # addiu
    if k < .35:
        return r(a, b, c, rng.choice([0x21, 0x23, 0x25, 0x24, 0x2A, 0x2B]))
    if k < .45:
        return i(0x0F, 0, b, rng.randint(0, 0xFFFF))    # lui
    if k < .55:
        return i(rng.choice([0x23, 0x2B, 0x21, 0x25, 0x3F, 0x1F]), rng.choice([29, 29, a]), b, rng.randint(0, 0x40))  # loads/stores
    if k < .6:
        return i(rng.choice([0x08, 0x18]), a, b, 1)     # trapping immediate
    if k < .65:
        return r(a, b, c, rng.choice([0x20, 0x22, 0x2C, 0x2E]))
    if k < .7:
        x = rng.choice(pool)
        return r(x, x, x, rng.choice([0x26, 0x23, 0x2F, 0x22]))
    if k < .75:
        return i(rng.choice([0x04, 0x05, 0x01]), a, b, 3)  # branch
    if k < .78:
        return (0x03 << 26) | 0x100                     # jal
    if k < .81:
        return r(a, 0, c, 0x09)                         # jalr
    if k < .85:
        return r(31, 0, 0, 0x08)                        # jr ra
    if k < .9:
        return rng.randint(0, 0xFFFFFFFF)               # unknown
    if k < .95:
        return r(0, b, c, rng.choice([0, 2, 3]), rng.randint(0, 31))  # shifts
    return i(0x11, 0, 0, 0)  # cop1


def reason(rng):
    pool = rng.choice([[2, 3, 4, 5, 6], [8, 9, 10, 11, 12, 13, 24, 25], [16, 17, 18, 19, 20, 30, 29], list(range(32))])
    words = []
    if rng.random() < .35:  # a clean compiled-looking prologue
        words.append(i(0x09, 29, 29, -0x20))
        if rng.random() < .6:
            words.append(i(0x2B, 29, rng.choice([16, 17, 30]), 0x10))
    for _ in range(rng.randint(0, 7)):
        words.append(word(rng, pool))
    return [words]


FUNCTIONS = {"mips_handwritten.reason": reason}
