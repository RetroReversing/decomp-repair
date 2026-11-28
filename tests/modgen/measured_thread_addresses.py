"""Generators for measured_thread_addresses (tests/module_diff.py): a thread setup listing, its C draft, and a symbol table.

`resolve` (a Python callable) travels as a table of [symbol, address] pairs; WRAPPERS runs the Python with `dict(table).get`."""
from decomprepair import measured_thread_addresses as module

SYMS = ["D_80001000", "D_80002000", "D_80003000", "g_queue", "g_msgs", "g_stack"]


def listing(rng, q, m, s, e, cq, ct, st, mismatch):
    L = [f"lui $a0, %hi({q})", f"addiu $a0, $a0, %lo({q})", f"lui $a1, %hi({m})", f"addiu $a1, $a1, %lo({m})", "addiu $a2, $zero, 1",
         "sw $ra, 28($sp)", f"jal {cq}", "sw $s0, 24($sp)", "lui $s0, %hi(D_80009000)", "addiu $s0, $s0, %lo(D_80009000)", "move $a0, $s0",
         "addiu $a1, $zero, 10", f"lui $a2, %hi({e})", f"addiu $a2, $a2, %lo({e})", f"lui $v0, %hi({s})", f"addiu $v0, $v0, %lo({s})",
         "sw $v0, 16($sp)", "addiu $v0, $zero, 127", "move $a3, $zero", f"jal {ct}", "sw $v0, 20($sp)", f"jal {st}", "move $a0, $s0"]
    if mismatch:
        L[rng.randrange(len(L))] = "nop"
    if rng.random() < .3:
        L[2] = L[2].replace("lui", "lui  ")
    return L


def make(rng):
    q, m, s = rng.sample(SYMS, 3)
    if rng.random() < .05:
        s = m
    e, cq, ct, st = "entry", "osCreateMesgQueue", "osCreateThread", "osStartThread"
    L = listing(rng, q, m, s, e, cq, ct, st, rng.random() < .1)
    rows = []
    for i, line in enumerate(L):
        changed = line.startswith("lui $a1") or line.startswith("lui $v0")
        rows.append([rng.choice(["o", "i"]) if changed and rng.random() < .95 else " ", line if rng.random() < .99 else "", "" if changed else line])
    pad = 9 + rng.choice([0] * 18 + [-1, 1])
    for i in range(pad):
        rows.insert(rng.randrange(len(rows) + 1), [rng.choice([" ", "o"]), "" if rng.random() < .995 else "nop", rng.choice(["", "nop"])])
    base = {sym: 0x80010000 + 0x1000 * i for i, sym in enumerate(SYMS)}
    names = dict(zip("qms", rng.sample(["D_80004000", "D_80005000", "D_80006000"], 3)))
    offs = {k: rng.choice([0, 0x10, 0x40, 0x100, "010"] if rng.random() < .02 else [0, 0x10, 0x40, 0x100]) for k in "qmst"}
    table = dict((v, base[x] - (0 if offs[k] == "010" else offs[k]) if rng.random() < .93 else 5) for k, v, x in (("q", names["q"], q), ("m", names["m"], m), ("s", names["s"], s)))
    if rng.random() < .1:
        table.pop(names["m"], None)
    table[q], table[m], table[s] = base[q], base[m], base[s]
    table["D_80007000"] = 0x80011000 - offs["t"] if offs["t"] != "010" else 0
    fmt = lambda o: o if isinstance(o, str) else hex(o)
    sp = rng.choice([" ", "\n    ", "\n"])
    body = (f"    {cq if rng.random() < .97 else 'other'}((char *)&{names['q']} + {fmt(offs['q'])}, (char *)&{names['m']} + {fmt(offs['m'])}, 1);{sp}"
            f"temp_s0 = (char *)&D_80007000 + {fmt(offs['t'])};{sp}{ct}(temp_s0, 0xA, &{e}, 0, (char *)&{names['s']} + {fmt(offs['s'])}, 0x7F);{sp}"
            f"{st}(temp_s0);")
    name = "func_80001234"
    pre = rng.choice(["", f"extern char {m}[];\n", f"extern char {m}[];\nextern char {s}[];\n", f"extern int {m};\n", f"extern char {m}[16];\n"])
    ret = rng.choice(["void", "void", "void", "s32"])
    src = f"{pre}{ret} {name}(void) {{\n    char *temp_s0;\n{body}\n}}\n"
    header = rng.choice(["", "", f"extern char {s}[];", f"extern char {m}[];\nextern char {s}[];", f"int {s};"])
    return [src, name if rng.random() < .97 else "x", header, rows, table]


FUNCTIONS = {"measured_thread_addresses.variants": make}
WRAPPERS = {"measured_thread_addresses.variants": lambda src, name, header, rows, table: module.variants(src, name, header, rows, dict(table).get)}
