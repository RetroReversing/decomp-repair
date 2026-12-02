"""Generators for shared_default_drafts (tests/module_diff.py): m2c switch drafts with their dispatch assembly and jump tables."""
from .common import mutate


def labels_for(rng, n):
    base = rng.choice([0x80001000, 0x8000A000])
    return [f".L{base + 16 * k:08X}" for k in range(n)]


def dispatch_asm(rng, sel, first, count, default, table, ra, masked=False, nop=False):
    r = rng.choice(["$v0", "$v1", "$t0"])
    if masked:
        head = [f"andi {sel}, {sel}, {rng.choice(['0xFF', '255', '0xffff'])}", f"sltiu {r}, {sel}, {count}", f"beqz {r}, {default}"]
        if nop:
            head.append("nop")
        head += [f"sll {r}, {sel}, 2", f"lui $at, %hi({table})", f"addu $at, $at, {r}", f"lw {r}, %lo({table})($at)", f"jr {r}", "nop"]
        return head
    return [f"addiu $sp, $sp, -24", f"addiu {sel}, {sel}, -{first}", f"sltiu {r}, {sel}, {count}", f"beqz {r}, {default}", f"sw $ra, {ra}($sp)",
            f"sll {r}, {sel}, 2", f"lui $at, %hi({table})", f"addu $at, $at, {r}", f"lw {r}, %lo({table})($at)", f"jr {r}", "nop"]


def table_data(table, targets, style=0):
    head = f"dlabel {table}" if style == 0 else f"{table}:"
    return head + "\n" + "\n".join(f"    .word {t}" for t in targets) + "\n"


def full_case(rng):
    n = rng.randint(2, 6)
    first = rng.randint(0, 3)
    nblocks = rng.randint(2, min(n, 4))
    blocks = [rng.randrange(nblocks) for _ in range(n)]
    for b in range(nblocks):
        if b not in blocks:
            blocks[rng.randrange(n)] = b
    used = sorted(set(blocks))
    default_block = rng.choice(used)
    order = used[:]
    rng.shuffle(order)
    labs = labels_for(rng, len(used) + 3)
    name_of = {b: labs[i] for i, b in enumerate(used)}
    epi = labs[-1]
    default = name_of[default_block]
    sel = rng.choice(["$a0", "$a0", "$a1"])
    table = rng.choice(["jtbl_8001", "D_1"])
    ra = rng.choice(["20", "0x14"])
    lines = dispatch_asm(rng, sel, first, n, default, table, ra)
    callee = {b: rng.choice(["fa", "fb", "fc", "fd", "fe"]) + str(b) for b in used}
    body = []
    for i, b in enumerate(order):
        body.append(f"{name_of[b]}:")
        body += [f"jal {callee[b]}", "nop"]
        if i + 1 < len(order):
            body += [f"j {epi}", "nop"]
    body += [f"{epi}:", f"lw $ra, {ra}($sp)", "jr $ra", "addiu $sp, $sp, 24"]
    if rng.random() < .1:
        body[-1] = "addiu $sp, $sp, 32"
    asm = "\n".join(lines + body) + "\n"
    data = table_data(table, [name_of[b] for b in blocks], rng.randint(0, 1))
    off = rng.choice(["temp_a", "off"])
    ordinary, fallback = [], []
    for b in order:
        cases = [first + i for i, x in enumerate(blocks) if x == b]
        labs_txt = "".join(f"case {c}: " for c in cases)
        if b == default_block:
            fallback.append(f"{labs_txt}{callee[b]}({off});")
        else:
            ordinary.append(f"{labs_txt}{callee[b]}({off}); return;")
    arg = "arg" + sel[-1]
    unk = "".join(f"M2C_UNK {callee[b]}(u32);  /* extern */\n" for b in used)
    ft = first if rng.random() > .05 else first + 1
    src = (f"{unk}void f(s32 {arg}) {{ u32 {off}; {off} = {arg} - {ft}; if ({off} < {n}) {{ switch ({arg}) {{ {' '.join(ordinary)} }} }} "
           f"else {{ {' '.join(fallback)} }} }}\n")
    src = mutate(rng, src, [("u32 ", "s32 "), (" - ", " + "), ("return;", ""), ("M2C_UNK", "int"), ("(u32);", "(s32);"), ("else", "else if (1)"),
                            ("void f", "static void f"), ("switch (", "switch  ("), ("fa", "fb")], rounds=(0, 0, 0, 0, 1))
    context = rng.choice(["", "", "int fa0;", "s32 arg0;"])
    return [src, "f", asm, data, context]


def masked_case(rng):
    n = rng.randint(3, 7)
    first = rng.randint(1, n - 1)
    labs = labels_for(rng, n + 2)
    default = labs[0]
    targets = [default] * first + labs[1:1 + (n - first)]
    if rng.random() < .1:
        targets[-1] = targets[-2]
    sel = rng.choice(["$a0", "$a1"])
    table = "jtbl_5"
    mask = rng.choice(["0xFF", "255", "0xffff", "0xF"])
    lines = dispatch_asm(rng, sel, first, n, default, table, "0", masked=True, nop=rng.random() < .5)
    lines += [f"{default}:", "jr $ra", "nop"] + [x for t in labs[1:] for x in (f"{t}:", "nop")]
    asm = "\n".join(lines) + "\n"
    data = table_data(table, targets, rng.randint(0, 1))
    arg = "arg" + sel[-1] if rng.random() > .05 else "arg2"
    temp = rng.choice(["temp_v0", "t"])
    cases = []
    for v in range(first, n):
        end = rng.choice(["break;", "return;", "break;", ""])
        cases.append(f"    case {v}:\n        foo{v}();\n        {end}\n")
    has_default = rng.random() < .4
    if has_default:
        cases.append("    default:\n        bar();\n        break;\n")
    pre = rng.choice(["", "", "s32 q; q = 1;\n    ", "foo = bar;\n    "])
    mt = rng.choice([mask, mask, "0xFF"])
    src = (f"void f(s32 {arg}) {{\n    u32 {temp};\n    {pre}{temp} = {arg} & {mt};\n    switch ({temp}) {{\n" + "".join(cases) + "    }\n}\n")
    src = mutate(rng, src, [("u32 ", "s32 "), ("case 2", "case 3"), ("break;", "x = 1;"), (temp, temp + " + 1"), ("switch (", "switch ("),
                            ("    default:", "    case 99:")], rounds=(0, 0, 0, 1))
    return [src, "f", asm, data]


def full_args(rng):
    return full_case(rng)


def labels_args(rng):
    return masked_case(rng)


def applies_args(rng):
    if rng.random() < .5:
        return [full_case(rng)[2]]
    if rng.random() < .5:
        return [masked_case(rng)[2]]
    return ["\n".join(rng.choice(["sltiu $v0, $a0, 3", "lui $at, %hi(x)", "nop", "addiu $sp, $sp, -8", "/* 10 80001234 0C000000 */ jal f"])
                      for _ in range(rng.randint(0, 6)))]


FUNCTIONS = {
    "shared_default_drafts.rewrite": full_args,
    "shared_default_drafts.explicit_default_labels": labels_args,
    "shared_default_drafts.applies": applies_args,
}
