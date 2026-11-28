"""Generators for mips_materializations (tests/module_diff.py): rows of (target, candidate, extra) instruction text with lui pairs."""
from decomprepair import mips_materializations

SYMS = ["D_80012340", "func_80001000", "sym", "D_1", "jtbl_8000ABCD", "STR_12", "D_123456789", "gArray", "x_y"]
REGS = ["$at", "$v0", "$t0", "$a0", "$s1"]


def imm(rng):
    return rng.choice(["0x8001", "0x0", "32768", "0xFFFF", "-1", "-0x8000", "65535", "65536", "0x10000", "0X7fff", "-0x8001", "0x8000", "0", "-0", "007", "0x00000000000000000000000000000000000001",
                       "99999999999999999999999999999999999999999", "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", str(rng.randint(-40000, 70000)), hex(rng.randint(0, 70000)), "٣"])


def pair_rows(rng):
    out = []
    for _ in range(rng.randint(0, 5)):
        reg = rng.choice(REGS)
        r2 = reg if rng.random() < .85 else rng.choice(REGS)
        if rng.random() < .35:
            sym = rng.choice(SYMS)
            lo_sym = sym if rng.random() < .85 else "other"
            out.append([f"lui {reg}, %hi({sym})", f"addiu {r2}, {r2}, %lo({lo_sym})"])
        elif rng.random() < .8:
            out.append([f"lui {reg}, {imm(rng)}", f"{rng.choice(['addiu', 'ori', 'addiu', 'ori', 'xori'])} {r2}, {rng.choice([reg, r2])}, {imm(rng)}"])
        else:
            out.append([rng.choice(["lw $v0, 0($a0)", "nop", "jr $ra", "lui $at", f"lui {reg}, ", f"addiu {reg}, {reg}, 1"]), rng.choice(["nop", f"addiu {reg}, {reg}, %lo(D_1)", "lui $a0, 0x1"])])
    flat = [t for pair in out for t in pair]
    if rng.random() < .1 and flat:  # break adjacency
        flat.insert(rng.randint(0, len(flat)), "nop")
    return flat


def rows(rng):
    texts = pair_rows(rng)
    other = pair_rows(rng)
    out = []
    for i, t in enumerate(texts):
        o = other[i] if i < len(other) else ""
        k = rng.random()
        row = [t, o, "x"]
        if k < .06:
            row = [t, o]
        elif k < .1:
            row = [t, o, "x", "y"]
        elif k < .14:
            row[0] = ""
        out.append(row)
    return out


def addresses(rng):
    return [rows(rng), rng.choice([0, 1, 1, 0, 2, 0, 1, -1, 3, 2])]


FUNCTIONS = {
    "mips_materializations.number": lambda rng: [rng.choice(["0x8001", "0X1f", "-0x10", "32768", "-5", "007", "0xDEADbeef", "-0X0", "12345678901234567890123456789012345678901234", "0x" + "F" * 40])],
    "mips_materializations.addresses": addresses,
}
WRAPPERS = {"mips_materializations.addresses": lambda rows, side: [[k, v] for k, v in mips_materializations.addresses(rows, side).items()]}
