"""Generators for mips_live_return_address (tests/module_diff.py): spimdisasm listings with lui/sw $ra address stores and calls."""
from decomprepair import mips_live_return_address


def I(op, rs, rt, imm):
    return (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)


def code_words(rng):
    out = []
    for _ in range(rng.randint(0, 14)):
        k = rng.random()
        hi = rng.choice([0x8001, 0x8002, 0xA000, 0x1F80])
        if k < .25:
            out += [I(0xF, 0, 1, hi), I(0x2B, 1, 31, rng.choice([0x1234, -4, 0x10, 0]))]  # lui $at; sw $ra, off($at)
        elif k < .3:
            out.append(I(0xF, 0, 1, hi))
        elif k < .38:
            out.append(I(0x2B, rng.choice([1, 1, 1, 29, 4]), 31, rng.choice([0x1234, -4, 0x10, 0])))  # sw $ra, off($at)
        elif k < .5:
            out.append(rng.choice([3, 3, 3]) << 26 | rng.getrandbits(26))  # jal
        elif k < .56:
            out.append((31 << 21) | (31 << 11) | 9)  # jalr $ra, $ra
        elif k < .62:
            out.append((rng.randint(0, 31) << 21) | (31 << 11) | rng.choice([9, 8, 0x21, 0x25]))  # SPECIAL with rd = ra
        elif k < .7:
            out.append(I(rng.choice([0x23, 0x09, 0x0D, 0x24, 0x2A, 0x0F]), rng.randint(0, 31), 31, rng.randint(0, 0xFFFF)))  # writes $ra
        elif k < .76:
            out.append(I(0x2B, 1, rng.randint(0, 31), 0x20))  # sw other
        elif k < .82:
            out.append(I(0x09, 1, 1, rng.randint(0, 0x100)))  # addiu $at
        elif k < .88:
            out.append(I(0x0D, 1, 1, rng.randint(0, 0x100)))  # ori $at
        else:
            out.append(rng.getrandbits(32))
    return out


def listing(rng):
    rows = []
    pc = rng.choice([0x80001000, 0x1000, 0, 0xFFFFFFFC, 0x80001000, 0xA0000000] if rng.random() > .04 else [0x1234567890123456789012345678901234, 0x1234567890123456789012345678901234567])
    for w in code_words(rng):
        if rng.random() < .12:
            pc += rng.choice([4, 8, -4, 0x100])
        row = "/* %s %s %08X */  %s" % (format(rng.randint(0, 0xFFFF), rng.choice(["X", "x"])), format(pc, rng.choice(["X", "x", "08X"])), w & 0xFFFFFFFF, rng.choice(["sw $ra, 0($at)", "nop", ""]))
        if rng.random() < .03:
            row = row.replace("*/", "")
        rows.append(row)
        pc += 4
        if rng.random() < .04:
            rows.append(rng.choice(["glabel x", "", "# c"]))
    sep = rng.choice(["\n", "\n", "\r\n", " "])
    return sep.join(rows)


def stores(rng):
    return [listing(rng), rng.random() < .5]


FUNCTIONS = {"mips_live_return_address.header": lambda rng: [], "mips_live_return_address.stores": stores}
WRAPPERS = {"mips_live_return_address.stores": lambda asm, after: sorted(mips_live_return_address.stores(asm, after_call=after))}
