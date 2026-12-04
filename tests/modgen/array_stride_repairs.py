"""Generators for array_stride_repairs: spimdisasm listings with affine address arithmetic, typed-field sources with measured evidence.

`observed` and `groups` (Python dicts of tuples and sets) travel flattened, and the wrappers rebuild them:
  observed: [[base_arg, index_arg, stride, offset, [type text, ...]], ...]  (widths as digit strings)
  groups:   [[register, stride, [[symbol, width], ...]], ...]
`evidence` answers a flat list of (base, index, stride, offset, [types sorted as text])."""
from decomprepair import array_stride_repairs as m

REGS = ["$a0", "$a1", "$a2", "$a3", "$t0", "$t1", "$t2", "$v0", "$zero"]
LOADS = ["lb", "lbu", "lh", "lhu", "lw", "lwc1"]
STORES = ["sb", "sh", "sw", "swc1"]


def listing(lines):
    return "\n".join(f"/* {i * 4:X} {0x80000000 + i * 4:08X} 00000000 */  {line}" for i, line in enumerate(lines))


def evidence_asm(rng):
    lines = []
    dst = rng.choice(["$t0", "$t1", "$v0"])
    if rng.random() < .8:
        # a strided address: index * k, plus a base
        index = rng.choice(["$a1", "$a2", "$a3"])
        base = rng.choice(["$a0", "$a0", "$a1"])
        lines.append(f"sll     {dst}, {index}, {rng.choice([0, 1, 2, 3, 4, 5, 6, 8])}")
        for _ in range(rng.choice([0, 1, 2])):
            lines.append(rng.choice([f"addu {dst}, {dst}, {index}", f"subu {dst}, {dst}, {index}", f"sll {dst}, {dst}, {rng.randint(1, 3)}",
                                     f"addiu {dst}, {dst}, {rng.choice([-4, 2, 4, 8, 0x10, 4, 8])}", f"move {dst}, {dst}", f"or {dst}, {dst}, $zero"]))
        lines.append(rng.choice([f"addu {dst}, {base}, {dst}", f"addu {dst}, {dst}, {base}", f"addu {dst}, {base}, {dst}", f"or {dst}, {base}, {dst}", f"subu {dst}, {dst}, {base}"]))
        for _ in range(rng.choice([1, 1, 2])):
            op = rng.choice(LOADS + STORES)
            off = rng.choice(["0", "4", "8", "0x2", "0xC", "6", "0", "4", "2", "012", "-4", "0x100", ""])
            lines.append(f"{op} {rng.choice(['$v1', '$f0', '$zero'])}, {off}({dst})")
    for _ in range(rng.randint(0, 4)):
        kind = rng.random()
        if kind < .15:
            lines.append(rng.choice(["nop", "jr $ra", "jal helper", "beqz $a0, .L1", "syscall", "break", "lw $t0, 0($sp)", "lui $t1, 0x8000", "b .L2", ""]))
        else:
            op = rng.choice(["move", "addu", "addiu", "sll", "or", "subu", "andi", "slt", "mfhi", "li", "addu", "sll"])
            a, b, c = (rng.choice(REGS) for _ in range(3))
            if op == "move":
                lines.append(f"move {a}, {b}")
            elif op in ("sll", "addiu", "andi"):
                lines.append(f"{op} {a}, {b}, {rng.choice(['1', '3', '8', '9', '0x10', '-1', '0xFFFF', '0'])}")
            elif op == "mfhi":
                lines.append(f"mfhi {a}")
            elif op == "li":
                lines.append(f"li {a}, 5")
            else:
                lines.append(f"{op} {a}, {b}, {c}")
    if rng.random() < .02:
        lines.insert(rng.randint(0, len(lines)), "# comment only")
    text = listing([x for x in lines if x != ""] if rng.random() < .995 else lines)
    return text


def evidence_args(rng):
    return [evidence_asm(rng)]


def _evidence(asm):
    out = []
    for (b, i), inner in m.evidence(asm).items():
        for (stride, offset), types in inner.items():
            out.append((b, i, stride, offset, sorted(str(t) for t in types)))
    return out


SRC = "int f(char *p, int i) { return M2C_FIELD(p + (i * 16), short *, 4); }"
SRC_PAREN = "int f(char *p, int i) { return M2C_FIELD((char *) p + i * 16, short *, 4); }"
SRC_TWO = ("int f(unsigned char *p, int i) {\n    s32 a = M2C_FIELD(p + (i * 12), s32 *, 0);\n"
           "    s16 b = M2C_FIELD(p + (i * 12), s16 *, 0x8);\n    return a + b;\n}\n")
SRC_FLOAT = "float f(void *p, s32 i) { return M2C_FIELD((u8 *) p + (i * 8), float *, 4); }"
EDITS = [
    ("short", "unsigned short"), ("short", "s16"), ("short", "int"), ("short", "float"), ("short", "char"), ("short", "u8"), ("short", "void *"), ("short *", "short  *"),
    ("char *p", "void *p"), ("char *p", "u8 *p"), ("char *p", "short *p"), ("char *p", "char *restrict p"), ("int i", "unsigned int i"), ("int i", "u32 i"), ("int i", "unsigned i"),
    ("int i", "short i"), ("int i", "int j"), ("return", "i++; return"), ("return", "p = 0; return"), ("return", "volatile int v; return"), ("(i * 16)", "(i * 0x10)"),
    ("(i * 16)", "(i * 020)"), ("(i * 16)", "(i * 8)"), ("(i * 16)", "i * 16"), ("p + (i", "p+(i"), ("4)", "0x4)"), ("4)", "5)"), ("4)", "8)"), ("4)", "04)"),
    ("4)", "2 /* c */)"), ("4)", "// x\n4)"), ("int f", "int g"), ("{ return", "{ int k = i; return"), ("M2C_FIELD", "M2C_FIELD /* x */"), ("i * 16", "i * 16 + 0"),
    (" return", "\n#pragma x\n return"), ("(char *) p", "(unsigned char *) p"), ("(char *) p", "(void *) p"), ("(char *) p", "p"), ("(char *) p", "(s8 *) p"),
]
TYPE_SETS = [["short"], ["short"], ["word"], ["4"], ["signed char"], ["unsigned short"], ["float"], ["short", "word"], ["2"], ["1"], ["unsigned char"], ["short", "4"], []]


def _mutate(rng, src, edits, rounds=(0, 0, 1, 1, 2, 3)):
    for _ in range(rng.choice(rounds)):
        old, new = rng.choice(edits)
        src = src.replace(old, new, 1)
    return src


DEFAULT_OBSERVED = {
    SRC: [[0, 1, 12, 4, ["short"]]],
    SRC_PAREN: [[0, 1, 12, 4, ["short"]]],
    SRC_TWO: [[0, 1, 12, 0, ["word"]], [0, 1, 12, 8, ["short"]]],
    SRC_FLOAT: [[0, 1, 8, 4, ["float"]]],
}


def variants_args(rng):
    base = rng.choice([SRC, SRC, SRC_PAREN, SRC_TWO, SRC_FLOAT])
    src = _mutate(rng, base, EDITS, (0, 0, 0, 1, 1, 2))
    name = "f" if rng.random() > .04 else rng.choice(["g", "missing"])
    header = rng.choice(["", "", "", "", "", "", "typedef int __repair_array_size;\n", "#pragma once\n", "#undef X\n"])
    observed = [list(e) for e in DEFAULT_OBSERVED[base]]
    for _ in range(rng.choice([0, 0, 0, 0, 1, 1, 2])):
        kind = rng.random()
        if kind < .2 and observed:
            observed.pop(rng.randrange(len(observed)))
        elif kind < .4 and observed:
            observed[rng.randrange(len(observed))][2] = rng.choice([8, 16, 20, 12])
        elif kind < .6 and observed:
            observed[rng.randrange(len(observed))][4] = rng.choice(TYPE_SETS)
        elif kind < .75 and observed:
            observed[rng.randrange(len(observed))][3] = rng.choice([0, 2, 4, 6, 8, 12])
        elif kind < .85 and observed:
            e = observed[rng.randrange(len(observed))]
            observed.append([e[0], e[1], rng.choice([8, 16, 24]), e[3], e[4]])
        elif kind < .92:
            observed.append([rng.choice([0, 1]), rng.choice([0, 1]), rng.choice([8, 12]), rng.choice([0, 4]), rng.choice(TYPE_SETS) or ["word"]])
        else:
            observed = [[1, 0, 12, 4, ["short"]]]
    observed = [e for e in observed if e[4]]
    return [src, name, header, observed]


def _variants(source, name, header, observed):
    nested = {}
    for b, i, stride, offset, types in observed:
        nested.setdefault((b, i), {}).setdefault((stride, offset), set()).update(int(t) if t.isdigit() else t for t in types)
    # a key whose inner dict is empty cannot be told apart from absence: not generated
    return m.variants(source, name, header, nested)


G1 = "extern char D_80000400[];\nint f(int i) { return *(short *)(D_80000400 + (i * 12)); }"
G2 = "extern unsigned short table[];\nint f(int i) { return table[i * 6]; }"
G3 = "extern s32 table[];\nint f(int i, int j) { return table[i * 4] + table[j * 4]; }"
G4 = "extern u8 D_80001000[];\nextern s16 D_80001100[];\nint f(int i) { return D_80001000[i * 8] + D_80001100[i * 4]; }"
GEDITS = [
    ("short", "int"), ("short", "unsigned short"), ("extern char", "extern u8"), ("extern char", "extern unsigned char"), ("extern unsigned short table[];", "extern unsigned short table[2];"),
    ("table[i * 6]", "table[i * 0x6]"), ("table[i * 6]", "table[i * 3]"), ("table[i * 6]", "table[6 * i]"), ("table[i * 6]", "(table[i * 6] /* c */)"), ("(i * 12)", "(i * 6)"),
    ("int f", "int g"), ("return", "volatile int v; return"), ("return", "i = 1; return"), ("return", "asm(\"\"); return"), ("D_80000400", "D_80000401"),
    ("extern unsigned short", "volatile extern unsigned short"), ("table[", "table [ "), ("extern s32 table[];", "extern s32 table[];\nextern s32 table[];"), ("i * 4", "i * 4U"),
    ("unsigned short", "unsigned  short"), ("extern", "extern const"), ("extern", "extern  "), ("table", "tbl"),
]


DEFAULT_GROUPS = {
    G1: [["$a0", 12, [["D_80000400", 2]]]],
    G2: [["$a0", 12, [["table", 2]]]],
    G3: [["$a0", 16, [["table", 4]]]],
    G4: [["$a0", 8, [["D_80001000", 1], ["D_80001100", 2]]]],
}


def global_args(rng):
    base = rng.choice([G1, G2, G3, G4, G2, G3])
    src = _mutate(rng, base, GEDITS, (0, 0, 0, 1, 1, 2))
    name = "f" if rng.random() > .04 else rng.choice(["g", "missing"])
    header = rng.choice(["", "", "", "", "", "extern unsigned short table[];\n", "#pragma x\n", "extern s32 table[];\n"])
    groups = [[r, st, [list(f) for f in fields]] for r, st, fields in DEFAULT_GROUPS[base]]
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        kind = rng.random()
        if kind < .25 and groups:
            g = groups[rng.randrange(len(groups))]
            g[2] = [[sym, rng.choice([1, 2, 2, 4, 4, 0, 8])] for sym, _ in g[2]]
        elif kind < .5 and groups:
            g = groups[rng.randrange(len(groups))]
            g[1] = rng.choice([8, 12, 16, 24, 4])
        elif kind < .8:
            key = (rng.choice(["$a1", "$a2"]), rng.choice([8, 12, 16]))
            if all((g[0], g[1]) != key for g in groups):
                groups.append([key[0], key[1], [[rng.choice(["table", "D_80000400", "D_80001000", "tbl"]), rng.choice([1, 2, 4])]]])
        else:
            groups = []
    return [src, name, header, groups]


def _global(source, name, header, groups):
    return m.global_variants(source, name, header, {(r, s): {sym: w for sym, w in fields} for r, s, fields in groups})


FUNCTIONS = {
    "array_stride_repairs.evidence": evidence_args,
    "array_stride_repairs.variants": variants_args,
    "array_stride_repairs.global_variants": global_args,
}
WRAPPERS = {
    "array_stride_repairs.evidence": _evidence,
    "array_stride_repairs.variants": _variants,
    "array_stride_repairs.global_variants": _global,
}
