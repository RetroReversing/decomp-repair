"""Generators for field_snapshot_copies (tests/module_diff.py): straight-line MIPS field copies and their m2c drafts."""
import random

from .common import mutate


def _case(rng):
    pointer = rng.random() < .6
    n = rng.randint(2, 4)
    kind, width, rd, wr = ("u16", 2, "lhu", "sh") if pointer else ("s32", 4, "lw", "sw")
    base = "$v0" if pointer else "$a0"
    regs = ["$v1", "$a0", "$v0", "$a1", "$a2", "$t0"] if pointer else ["$v0", "$v1", "$a1", "$a2", "$t0", "$t1"]
    offs = rng.sample(range(1, 12), n)
    offs = [o * width for o in offs]
    dests = [("dest", 0x10 * i + rng.choice([0, 0, 2, 0x8000])) for i in range(n)]
    syms = rng.sample(["dest", "state", "last", "out"], n)
    dests = [(syms[i], dests[i][1] if rng.random() < .8 else 0) for i in range(n)]
    asm = ["glabel copy_fields"]
    psym, poff = "state", 0x20
    if pointer:
        asm += [f"lui $v0, %hi({psym} + 0x20)", f"lw $v0, %lo({psym} + {poff})($v0)"]
    order = list(range(n))
    seq = []
    mode = rng.random()
    if mode < .5:
        seq = [("L", i) for i in order] + [("S", i) for i in rng.sample(order, n)]
    else:
        seq = [("L", 0)]
        pend = [0]
        nxt = 1
        while nxt < n or pend:
            if nxt < n and (not pend or rng.random() < .5):
                seq.append(("L", nxt)); pend.append(nxt); nxt += 1
            else:
                seq.append(("S", pend.pop(rng.randrange(len(pend)))))
    # registers: slot i gets regs[i], the base replaced by the first load when needed
    reg = {}
    for i in range(n):
        reg[i] = regs[i % len(regs)]
        if rng.random() < .05:
            reg[i] = regs[0]
    for op, i in seq:
        if op == "L":
            off = offs[i]
            asm.append(f"{rd} {reg[i]}, {hex(off) if rng.random() < .7 else off}({base})")
        else:
            sym, o = dests[i]
            if o and rng.random() < .5:
                rel = f"{sym} + {o}" if o < 0x8000 else f"{sym} + (0x8000 & 0xFFFF)"
                hi = f"{sym} + {o}"
            else:
                rel = hi = sym if not o else f"{sym} + {o}"
            asm.append(f"lui $at, %hi({hi})")
            asm.append(f"{wr} {reg[i]}, %lo({rel})($at)")
    # swap the last two lines so the last store is the delay slot of `jr $ra`
    tail = asm[-2:]
    asm = asm[:-2] + ["jr $ra"] + tail[:1] + tail[1:] if rng.random() < .0 else asm[:-1] + ["jr $ra", asm[-1]]
    asm.append("endlabel copy_fields")
    text = "\n".join(asm)
    if rng.random() < .15:
        text = text.replace(rng.choice([rd, wr, "lui $at", "%hi", "$at"]), rng.choice(["lh", "sw", "lui $v1", "%lo", "$v1"]), 1)
    # the draft
    lines = []
    for i in range(n):
        sym, o = dests[i]
        if pointer:
            val = f"M2C_FIELD(M2C_FIELD(&{psym}, void **, 0x20), u16 *, {hex(offs[i])})"
        else:
            val = f"M2C_FIELD(arg0, s32 *, {hex(offs[i])})"
        if rng.random() < .3:
            val = f"({kind}) " + val
        lines.append(f"    M2C_FIELD(&{sym}, {kind} *, {hex(o)}) = {val};")
    rng.shuffle(lines)
    if rng.random() < .05:
        lines.append("    notify();")
    if rng.random() < .05:
        lines.pop()
    sig = "void copy_fields(void)" if pointer else "void copy_fields(void *arg0)"
    if rng.random() < .05:
        sig = "s32 copy_fields(void)"
    source = sig + " {\n" + "\n".join(lines) + "\n}\n"
    source = mutate(rng, source, [("void **, 0x20", "void **, 0x24"), ("M2C_FIELD(", "M2C_FIELD ("), ("u16 *", "s16 *"), ("0x", "0X")], (0, 0, 0, 0, 1))
    return [source, rng.choice(["copy_fields"] * 15 + ["other"]), text, rng.choice(["", "", "extern int x;\n", "int __repair_field_snapshot0;"])]


def asm_only(rng):
    return [_case(rng)[2]]


FUNCTIONS = {"field_snapshot_copies.rewrite": _case, "field_snapshot_copies.applies": asm_only}
