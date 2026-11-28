"""Generators for mips_regions (tests/module_diff.py): target-text MIPS listings with branches, calls and delay slots."""
from decomprepair import mips_regions

REGS = ["$v0", "$v1", "$a0", "$a1", "$t0", "$t1", "$s0", "$ra", "$zero", "$sp", "$f0"]
SIMPLE = ["addiu {r}, {r}, 4", "addu {r}, {r}, {r}", "lw {r}, 0x10({r})", "sw {r}, 4({r})", "lui {r}, 0x8000", "move {r}, {r}", "nop", "li {r}, 3",
          "slt {r}, {r}, {r}", "mflo {r}", "mult {r}, {r}", "sll {r}, {r}, 2", "or {r}, {r}, {r}", "la {r}, sym"]
CONDS = ["beq", "bne", "beqz", "bnez", "bgtz", "blez", "bltz", "bgez", "bnel", "bc1t", "bc1fl"]
ODD = ["bfoo {r}, 8", "break", "syscall", ".word 0x1", "eret", "jal", "jalr {r}", "jr $ra", "j 8", "b 12", "bgezall {r}, 4", "teq {r}, {r}", "  "]


def instruction(rng, n, symbol):
    r = lambda: rng.choice(REGS)
    k = rng.random()
    if k < .55:
        return rng.choice(SIMPLE).format(r=r()) if False else rng.choice(SIMPLE).replace("{r}", "\0").replace("\0", "{}").format(*[r() for _ in range(4)])
    if k < .8:
        op = rng.choice(CONDS)
        target = rng.choice([f"0x{4 * rng.randrange(n):x}", f".L{4 * rng.randrange(n):X}", str(4 * rng.randrange(n)), f"{symbol}+0x{4 * rng.randrange(n):x}",
                             f"0x{4 * rng.randrange(n):x} [bytes 0a0b]", "label", f"0x{4 * rng.randrange(n) + 1:x}", f"0x{4 * n + 8:x}", "0x9999999999999999999999999"])
        regs = {"beq": 2, "bne": 2, "bc1t": 0, "bc1fl": 0}.get(op, 1)
        return f"{op} " + ", ".join([r() for _ in range(regs)] + [target])
    if k < .9:
        return rng.choice(["jal 0x100", "jal func", "jalr $t9", "jr $ra", "j 0x8", "b 0x4", "bal 0x10"]).replace("0x8", f"0x{4 * rng.randrange(n):x}")
    return rng.choice(ODD).format(r=r())


def targets(rng):
    n = rng.randint(1, 14) if rng.random() < .995 else rng.randint(8190, 8195)
    symbol = rng.choice(["func", "fn_1", "a.b"])
    rows = []
    for i in range(n):
        rows.append(instruction(rng, n, symbol))
    # place branches with delay slots more often: a nop after each transfer
    out = []
    for text in rows:
        out.append(text)
        if text.split() and (text.split()[0] in CONDS or text.split()[0] in ("jal", "jalr", "jr", "j", "b", "bal")) and rng.random() < .8:
            out.append(rng.choice(["nop", "addiu $t0, $t0, 1"]))
    out = out[:n] if len(out) > n and rng.random() < .5 else out
    out = [("  " + x + " ") if rng.random() < .05 else x for x in out]
    return out, symbol


def clean(rng):
    """A well-formed listing: every transfer has its delay slot and every direct target is an instruction that is not one."""
    symbol = rng.choice(["func", "fn_1"])
    n = rng.randint(2, 14)
    r = lambda: rng.choice(REGS)
    body = []  # (text with {T} for a target, is_transfer)
    while len(body) < n:
        k = rng.random()
        if k < .6:
            body.append((rng.choice(SIMPLE).replace("{r}", "{}").format(*[r() for _ in range(4)]), False))
        elif k < .85:
            op = rng.choice(CONDS)
            regs = {"beq": 2, "bne": 2, "bc1t": 0, "bc1fl": 0}.get(op, 1)
            body.append((f"{op} " + ", ".join([r() for _ in range(regs)] + ["{T}"]), True))
        else:
            body.append((rng.choice(["jal 0x100", "jalr $t9", "jr $ra", "j {T}", "b {T}", "bal 0x10", "jal func"]), True))
    rows, delay = [], set()
    for text, transfer in body:
        rows.append(text)
        if transfer:
            delay.add(len(rows))
            rows.append(rng.choice(["nop", "addiu $t0, $t0, 1", "move $a0, $v0"]))
    free = [i for i in range(len(rows)) if i not in delay] or [0]
    out = []
    for text in rows:
        d = 4 * rng.choice(free)
        form = rng.choice([f"0x{d:x}", f".L{d:X}", str(d), f"{symbol}+0x{d:x}", f"0x{d:x} [bytes 0a0b]"])
        out.append(text.replace("{T}", form) if rng.random() < .97 else text.replace("{T}", "label"))
    return out, symbol


def read(rng):
    t, symbol = clean(rng) if rng.random() < .75 else targets(rng)
    return [t, rng.choice([None, symbol, symbol, "", "xyz"])]


FUNCTIONS = {"mips_regions.read": read}
WRAPPERS = {"mips_regions.read": lambda t, symbol: mips_regions.read(t, symbol=symbol)}
