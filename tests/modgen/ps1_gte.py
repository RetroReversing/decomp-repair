"""Generators for ps1_gte: `header()` takes nothing; `supported(word)` gets GTE-shaped instruction words."""
from decomprepair import ps1_gte


def header(rng):
    return []


def word(rng):
    opcode = rng.choice([0x32, 0x3A, 0x12, 0x12, 0x12, rng.randrange(64)])
    w = (opcode << 26) | (rng.randrange(32) << 16) | (rng.randrange(32) << 11)
    if opcode == 0x12:
        pick = rng.random()
        if pick < .4:
            w |= (1 << 25) | rng.choice(list(ps1_gte.COMMANDS.values()))
            if rng.random() < .3:
                w ^= 1 << rng.randrange(25)
        else:
            w |= rng.choice([0, 2, 4, 6, rng.randrange(32)]) << 21
    else:
        w |= rng.randrange(1 << 11)
    return [w]


FUNCTIONS = {"ps1_gte.header": header, "ps1_gte.supported": word}
