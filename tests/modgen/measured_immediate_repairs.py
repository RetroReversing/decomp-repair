"""Generators for measured_immediate_repairs (tests/module_diff.py): near-exact diffs whose one or two changed rows name a source literal."""


def same(text):
    return (' ', text, text)


def pick_num(rng):
    return rng.choice(["3", "7", "12", "332", "0x10", "0xab", "1", "0", "4", "0x18", "14", "40000", "99999999999999999999999999999999999999999"])


def lit(rng, n):
    return rng.choice([n, n, n + "U", n + "L", n + "u"])


def call_case(rng):
    a, b = rng.sample(["3", "7", "1", "12", "332", "0x10"], 2)
    callee = rng.choice(["pick", "pick", "create", "g"])
    n_args = rng.randint(1, 3)
    args = [lit(rng, a), lit(rng, b), "x"][:n_args]
    rng.shuffle(args)
    extra = rng.choice(["", f"check({a}); ", f"return base + {callee}({a}, read({a}, {a}));"])
    source = f"int f(int x) {{ {extra if rng.random() < .3 else ''}return {callee}({', '.join(args)}); }}"
    rows = []
    for k, old in enumerate(args[:2]):
        if old == "x":
            continue
        new = pick_num(rng) if rng.random() < .8 else old.rstrip("ULul")
        reg = f"$a{k if rng.random() < .9 else rng.randint(0, 5)}"
        op = rng.choice(["addiu", "addiu", "ori"])
        rows.append(('i', f"{op} {reg}, $zero, {new}", f"{op} {reg}, $zero, {old.rstrip('ULul')}"))
    rows += [same(rng.choice(["sw $ra, 20($sp)", "move $a1, $v1", "bnez $t0, other", "nop", f"addiu $a{rng.randint(0, 3)}, $a0, 1"])) for _ in range(rng.randint(0, 2))]
    rows += [same(f"jal {callee if rng.random() < .9 else 'other'}"), same("nop")]
    if rng.random() < .1:
        rows.append(('r', 'move $a1, $v0', 'move $a2, $v0'))
    return source, rows


def mask_case(rng):
    old = rng.choice(["0x10", "0x1", "8", "16U"])
    new = rng.choice(["4", "0x8", "1"])
    reg = rng.choice(["$v0", "$v1"])
    src = rng.choice([f"int f(int x) {{ if (!(x & {old})) return 0; return x; }}", f"int f(int x) {{ if ((x & {old}) && (y & {old})) return 0; return x; }}",
                      f"int f(int x) {{ return (x & {old}); }}", f"int f(int x) {{ if (x & {old}) return 1; return (x & 7); }}"])
    rows = [('i', f"andi {reg}, $v1, {new}", f"andi {rng.choice([reg, '$a0'])}, $v1, {old.rstrip('U')}"),
            same(rng.choice([f"bnez {reg}, next", f"beqzl {reg}, next", "bnez $a0, next", "nop", f"bne {reg}, $zero, x"]))]
    if rng.random() < .1:
        rows = rows[:1]
    return src, rows


def offset_case(rng):
    op = rng.choice(["sb", "lb", "lw", "sw", "lh", "lbu", "sh", "lhu"])
    old, new = rng.choice(["1", "0x10", "4", "2", "0x7fff", "0x8000"]), rng.choice(["", "0", "0x18", "8", "-4", "0x1"])
    base = rng.choice(["$v0", "$v1", "$sp", "$gp", "$a0"])
    ty = rng.choice(["s8", "u8", "s16", "s32", "u32", "u16"])
    src = rng.choice([f"void f(char *p) {{ M2C_FIELD(p, {ty} *, {old}) = 0; }}", f"int f(char *p) {{ return M2C_FIELD(p, {ty} *, {old}); }}",
                      f"int f(void *p) {{ return *(s32 *)((char *)p + {old}); }}", f"int f(void *p) {{ return *(s16 *)((u8 *)p + {old}) = 3; }}",
                      f"int f(void *p) {{ return *(u8 *)((s8 *)p + {old}); }}", f"void f(char *p) {{ M2C_FIELD(p, {ty} *, {old}) = 0; M2C_FIELD(p, {ty} *, {old}); }}"])
    r = rng.choice(["$zero", "$v0"]) if op.startswith("s") else "$v0"
    base2 = base if rng.random() < .9 else "$a1"
    return src, [('i', f"{op} {r}, {new}({base})", f"{op} {r}, {old}({base2})")]


def store_case(rng):
    value = rng.choice([0xAB, 0xAB, 0xFF, 0x80, 0x7F, 0xAA])
    neg = 256 - value if rng.random() < .9 else 85
    sym = rng.choice(["flag", "flag", "gx"])
    ty = rng.choice(["s8", "s8", "signed char", "u8", "volatile s8"])
    body = rng.choice([f"{sym} = 0x{value:X};", f"{sym} = 0x{value:X};\n    {sym} = 1;", f"s8 {sym};\n    {sym} = 0x{value:X};", f"{sym} = 0xAA;"])
    src = f"\nextern {ty} {sym};\nvoid f(void) {{\n    {body}\n}}\n"
    hexed = rng.choice(["0x%x" % value, str(value)])
    r1 = rng.choice(["$v0"] * 6 + ["$a0"])
    base = rng.choice(["$at"] * 4 + ["$v1"])
    sb = f"sb {r1}, %lo({sym})({base})"
    if rng.random() < .8:
        rows = [('i', f"addiu {r1}, $zero, {hexed}", f"addiu {r1}, $zero, -{rng.choice([hex(neg), str(neg)])}"), same(f"lui {base}, %hi({sym})")]
        rows += [same("jr $ra"), same(sb)] if rng.random() < .6 else [same(sb), same("nop")]
        if rng.random() < .15:
            rows[-1] = same(rng.choice(["nop", sb.replace("sb", "sh")]))
    else:
        rows = [('i', f"addiu {r1}, $zero, {hexed}", f"addiu {rng.choice([r1, '$v1'])}, $zero, -{rng.choice([hex(neg), str(neg)])}"),
                same(rng.choice([f"lui $at, %hi({sym})", f"lui {r1}, %hi({sym})", f"lui $at, %hi({sym}2)"])),
                same(rng.choice(["jr $ra", "nop", sb])), same(rng.choice([sb, "nop"]))]
        rows = rows[:rng.choice([4, 4, 4, 3, 2])]
    if rng.random() < .15:
        rows.insert(0, ('r', 'or $a0, $a0, $v1', 'or $v0, $v0, $v1'))
    return src, rows


def args(rng):
    kind = rng.choice([call_case, call_case, mask_case, offset_case, offset_case, store_case, store_case])
    src, rows = kind(rng)
    if rng.random() < .05:
        rows.append(('i', 'addiu $a0, $zero, 1', 'addiu $a0, $zero, 1'))
    if rng.random() < .05:
        src = src.replace("f(", "f2(", 1)
    return [src, rng.choice(["f"] * 19 + ["g"]), [list(r) for r in rows]]


FUNCTIONS = {"measured_immediate_repairs.variants": args}
