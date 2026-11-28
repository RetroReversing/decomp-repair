"""Generators for mips_search (tests/module_diff.py): displayed diff rows (marker, target text, candidate text)."""
import re

GPR = ["$v0", "$v1", "$a0", "$a1", "$a2", "$a3", "$t0", "$t1", "$t2", "$t9", "$s0", "$s1", "$s7"]
OTHER = ["$f0", "$sp", "$zero", "$ra", "$gp", "$k0"]
TEMPLATES = ["addu {0}, {1}, {2}", "move {0}, {1}", "lw {0}, 0x10({1})", "sw {0}, 4({1})", "addiu {0}, {1}, 8", "or {0}, {1}, {2}", "lui {0}, 0x8000", "nop"]
BRANCH = ["beq {0}, {1}, 0x20", "bne {0}, {1}, .L10", "beqz {0}, 0x30", "b 0x40", "j 0x80", "bc1t 0x8", "bnel {0}, {1}, 0x4", "bgtz {0}, 0x4"]
SLOTT = ["jr $ra", "jal 0x100", "jalr $t9"] + BRANCH
MARK = [" ", "r", "o", "<", ">", "|", "x"]


def text(rng, pool=GPR):
    t = rng.choice(TEMPLATES)
    return t.format(*[rng.choice(pool) for _ in range(3)])


def renamed(t, mapping):
    return re.sub(r"\$\w+", lambda m: mapping.get(m.group(0), m.group(0)), t)


def chain_rows(rng):
    regs = rng.sample(GPR, rng.randint(2, 5))
    mapping = {a: b for a, b in zip(regs, regs[1:])}
    if rng.random() < .1:
        mapping[regs[-1]] = regs[0]
    if rng.random() < .1:
        mapping[rng.choice(OTHER)] = rng.choice(GPR)
    rows = []
    for _ in range(rng.randint(1, 16)):
        t = text(rng, regs + (OTHER if rng.random() < .1 else []))
        right = renamed(t, mapping)
        if rng.random() < .05:
            right = right.replace("addu", "subu").replace("move", "or")
        rows.append(["r", t, right])
    if rng.random() < .4:
        rows.insert(rng.randrange(len(rows) + 1), [" ", text(rng), text(rng)])
    if rng.random() < .2:
        rows.insert(rng.randrange(len(rows) + 1), ["o", text(rng), ""])
    return rows


def rotation_rows(rng):
    c, p = rng.sample(GPR, 2)
    if rng.random() < .1:
        p = c
    items = [f"move {c}, $v0", f"lui {p}, 0x8000" if rng.random() < .95 else f"lui {p}", f"addiu {p}, {p}, 0x10" if rng.random() < .9 else f"addiu {c}, {p}, 4"]
    left, right = list(items), list(items)
    rng.shuffle(right)
    if rng.random() < .1:
        right[0] = right[0] + " "
    if rng.random() < .1:
        right[rng.randrange(3)] = text(rng)
    pad = lambda: [" ", text(rng), ""] if False else [" ", "nop", "nop"]
    if rng.random() < .5:
        return [["o", a, b] for a, b in zip(left, right)] + [pad()]
    k = rng.randrange(3)
    rows = [["o", left[k], ""], pad() if rng.random() < .7 else ["r", left[(k + 1) % 3], right[(k + 1) % 3]], ["o", "", right[k]]]
    rows += [["o", left[j], right[j]] for j in range(3) if j != k][:rng.randint(0, 2)]
    rng.shuffle(rows) if rng.random() < .1 else None
    return rows


def branch_rows(rng):
    rows = []
    for _ in range(rng.randint(1, 10)):
        if rng.random() < .5:
            t = rng.choice(SLOTT).format(*[rng.choice(GPR) for _ in range(3)])
            u = t if rng.random() < .5 else rng.choice(SLOTT).format(*[rng.choice(GPR) for _ in range(3)])
            if rng.random() < .15:
                u = t.rsplit(" ", 1)[0] + " 0x99"
            rows.append([rng.choice(MARK), t, u if rng.random() < .8 else ""])
            if rng.random() < .15:
                rows[-1][2 if rng.random() < .5 else 1] = ""
        else:
            rows.append([rng.choice(MARK), text(rng), text(rng) if rng.random() < .8 else ""])
        if rng.random() < .5:
            rows.append([rng.choice(MARK), rng.choice(["nop", text(rng)]), rng.choice(["nop", text(rng), ""])])
    return rows


def plain_rows(rng):
    return [[rng.choice(MARK), rng.choice(["", "nop", "j 0x4", "bne a0, a1, 0x8", "stw r3, 4(r1)", "jal 0x1", "$f"]),
             rng.choice(["", "nop", "j 0x8", "ba 0x4", " b  , 0x10 "])] for _ in range(rng.randint(0, 6))]


def rows(rng):
    k = rng.random()
    if k < .3:
        r = chain_rows(rng)
    elif k < .45:
        r = rotation_rows(rng)
    elif k < .8:
        r = branch_rows(rng)
    else:
        r = plain_rows(rng)
    if rng.random() < .15:
        r += rng.choice([chain_rows, rotation_rows, branch_rows])(rng)
    if rng.random() < .01:
        r = r * 2000
    return r


def read(rng):
    return [rows(rng)]


def rotation(rng):
    return [rotation_rows(rng) + (branch_rows(rng) if rng.random() < .2 else [])] if rng.random() < .8 else [rows(rng)]


FUNCTIONS = {"mips_search.read": read, "mips_search.return_copy_rotation": rotation}
