"""Generators for mips_templates (tests/module_diff.py): tiny leaf functions as raw words, and tail-call wrappers."""
import json

JR = 0x03e00008


def itype(op, rs, rt, imm):
    return op << 26 | rs << 21 | rt << 16 | imm & 0xffff


def rtype(rs, rt, rd, funct, sh=0):
    return rs << 21 | rt << 16 | rd << 11 | sh << 6 | funct


def body(rng):
    reg = lambda: rng.choice([0, 4, 5, 6, 7, 4, 5, 6, 7, 8])
    k = rng.choice([0, 0, 0, 1, 1, 1, 2, 2, 3, 3, 4, 5, 8])
    if k == 0:
        return itype(rng.choice([9, 13, 10, 11]), reg(), rng.choice([2, 2, 2, 3]), rng.choice([0, 1, 5, 0x7fff, 0x8000, 0xfff0, 0xffff, 100]))
    if k == 1:
        return rtype(reg(), reg(), rng.choice([2, 2, 2, 3]), rng.choice([0x21, 0x23, 0x24, 0x25, 0x26, 0x2a, 0x20]), rng.choice([0, 0, 0, 1]))
    if k == 2:
        return itype(rng.choice([32, 36, 33, 37, 35, 34, 38]), rng.choice([4, 4, 4, 5]), rng.choice([2, 2, 3]), rng.choice([0, 4, 0xfffc, 0x10]))
    if k == 3:
        return itype(rng.choice([40, 41, 43, 42]), rng.choice([4, 4, 5]), rng.choice([5, 5, 6]), rng.choice([0, 8, 0xfff8]))
    if k == 4:
        return 0
    if k == 5:
        return itype(15, 0, 2, 3)
    return rng.getrandbits(32)


def fn_dict(rng, target, relocs, vram, name):
    return {"name": name, "target": target, "relocs": relocs, "vram": vram}


def candidates(rng):
    big = rng.random() < .8
    pack = lambda ws: b"".join(w.to_bytes(4, "big" if big else "little") for w in ws)
    name = rng.choice(["func_80001000", "f", "fn_1"])
    r = rng.random()
    symbols = None
    relocs = rng.choice([None, "", "[]"])
    vram = rng.choice([None, 0x80001000, 0x80001000, 0, 0x1000])
    if r < .35:  # a tail-call wrapper
        j = 2 << 26 | rng.randrange(1 << 26)
        target = pack([j, 0 if rng.random() < .9 else rng.getrandbits(32)])
        address = (((vram or 0) + 4) & 0xf0000000) | ((j & 0x3ffffff) << 2)
        if rng.random() < .4:
            address = rng.choice([0x80002000, 0x80003000])
            relocs = json.dumps([[0, 4, address]] if rng.random() < .85 else rng.choice([[[0, 4, address], [4, 4, 1]], [[0, 5, address]], [[0, 4]], [[4, 4, address]]]))
        symbols = rng.choice([None, {}, {address: rng.choice(["callee", name, ""])}, {address: "callee", 5: "z"}])
    elif r < .9:
        ops = [body(rng)]
        if rng.random() < .1:
            ops.append(body(rng))
        ws = [JR] + ops + ([0] if rng.random() < .5 else [])
        if rng.random() < .5:
            ws = ops[:1] + [JR] + [0] * rng.randint(0, 2)
        if rng.random() < .1:
            ws = ws + [JR]
        if rng.random() < .1:
            ws = [rng.getrandbits(32) for _ in range(rng.randint(2, 9))]
        if rng.random() < .1:
            ws = [0, 0, 0, JR, 0][:rng.randint(2, 5)]
        if rng.random() < .1:
            relocs = json.dumps([[0, 4, 5]])
        target = pack(ws)
    else:
        target = rng.choice([None, b"", b"\0" * 4, pack([JR, 0] * 20), pack([JR, 0, 1]) [:7], pack([JR, 0, 0, 0])])
    return [fn_dict(rng, target, relocs, vram, name), big, symbols]


FUNCTIONS = {"mips_templates.candidates": candidates}
