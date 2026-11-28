"""Generators for mips_addresses (tests/module_diff.py): lui/addiu/ori/load sequences, and annotated assembly listings."""
from .mips_templates import itype, rtype

BASES = [0x80000000, 0x80100000, 0xa4000000, 0x1234, 0xffff]


def sequence(rng):
    """Words that build and use addresses, with the clobbers that discard them."""
    ws = []
    for _ in range(rng.randint(1, 14)):
        r = lambda: rng.choice([0, 2, 3, 4, 8, 9, 10, 29])
        k = rng.randrange(12)
        if k < 6 and rng.random() < .7:  # a lui and a use of its register
            reg = rng.choice([2, 3, 4, 8, 9])
            ws.append(itype(15, 0, reg, rng.choice([0x8000, 0x8010, 0xa400, 0xffff, rng.getrandbits(16)])))
            use = rng.choice([9, 13, 35, 43, 33, 49, 40])
            ws.append(itype(use, reg, rng.choice([reg, 2, 4, 0]), rng.choice([0x10, 0x8000, 0xfff0, 0, 4])))
            continue
        if k < 3:
            ws.append(itype(15, 0, r(), rng.choice([0x8000, 0x8010, 0xa400, 0x1, 0xffff, rng.getrandbits(16)])))
        elif k < 5:
            ws.append(itype(rng.choice([9, 13]), r(), r(), rng.choice([0x10, 0x8000, 0xffff, 0xfff0, rng.getrandbits(16)])))
        elif k < 8:
            ws.append(itype(rng.choice([32, 33, 35, 36, 37, 39, 40, 41, 43, 49, 53, 55, 57, 61, 63]), r(), r(), rng.choice([0, 4, 0x8000, 0xfffc, 0x20])))
        elif k == 8:
            ws.append(rtype(r(), r(), r(), rng.choice([0x21, 0x25, 0x08, 0x09, 0x0c, 0x0d, 0x18, 0x00])))
        elif k == 9:
            ws.append(0)
        elif k == 10:
            ws.append(itype(rng.choice([4, 5, 2, 3, 1, 0x11, 0x2f]), r(), r(), rng.randrange(8)))
        else:
            ws.append(rng.getrandbits(32))
    return ws


def pack(ws, big):
    return b"".join((w & 0xffffffff).to_bytes(4, "big" if big else "little") for w in ws)


def resolved(rng):
    big = rng.random() < .75
    code = pack(sequence(rng), big)
    if rng.random() < .03:
        code += b"\0"
    return [code, big]


def listing(rng):
    ws = sequence(rng)
    pc = rng.choice([0x80001000, 0, 0xffffffff, 0x1000])
    lines = []
    for i, w in enumerate(ws):
        if rng.random() < .1:
            pc += rng.choice([4, 8, -8, 12])
        word = f"{w & 0xffffffff:08X}" if rng.random() < .8 else f"{w & 0xffffffff:08x}"
        lines.append(rng.choice([f"/* {i * 4:X} {pc:08X} {word} */"] * 6 + [f"/* {i * 4:X}  {pc:X}\t{word}  */", f"/* {i} {pc:X} {word[:7]} */", f"/*{i:X} {pc:08X} {word}*/"]) + rng.choice(["", "  nop", " lui $at, 0x8000"]))
        pc += 4
    return "\n".join(lines)


def addresses(rng):
    return [rng.choice([None, "", "no listing here"] + [listing(rng)] * 20)]


def aligned(rng):
    big = rng.random() < .75
    t, c = sequence(rng), sequence(rng)
    if rng.random() < .5:
        c = list(t)
        if rng.random() < .7 and c:
            c[rng.randrange(len(c))] ^= rng.choice([1, 0x10000, 4 << 21])
    rows, ti, ci = [], 0, 0
    while ti < len(t) or ci < len(c):
        k = rng.random()
        if ti < len(t) and ci < len(c) and k < .7:
            rows.append([" ", "insn", "insn"])
            ti += 1
            ci += 1
        elif ti < len(t) and (k < .85 or ci >= len(c)):
            rows.append(["o", "insn", ""])
            ti += 1
        else:
            rows.append(["o", "", "insn"])
            ci += 1
    tb, cb = pack(t, big), pack(c, big)
    if rng.random() < .08:
        rows.append(["o", "", ""])
        if rng.random() < .5:
            rows.append(["o", "x", ""])
    return [rows, tb, cb, big]


FUNCTIONS = {"mips_addresses.resolved": resolved, "mips_addresses.addresses": addresses, "mips_addresses.aligned": aligned}
