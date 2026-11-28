"""Generators for measured_ido_index_update: target/candidate assembly rows with the IDO index and update shapes (and near misses) plus
the C `temp = owner->count; owner->array[temp].member = temp; ... owner->count += 1;` they rewrite."""
NAME = "func_80001234"
NUMS = ["0x10", "16", "0x2c", "8"]
SP = ["0x18", "0x1c"]


def target_asm(st, fl, st2, fl2):
    return [f"lw $t7, {st}($sp)", f"lw $t9, {fl}($t7)", "sll $t6, $t9, 2", "addu $t6, $t6, $t9", "sll $t6, $t6, 3", "addu $t0, $t7, $t6", "sw $t9, 4($t0)",
            f"lw $s0, {st2}($sp)", f"lw $t3, {fl2}($s0)", "addiu $t5, $t3, 1", f"sw $t5, {fl2}($s0)"]


def cand_asm(st, fl, st2, fl2):
    return [f"lw $t7, {st}($sp)", f"lw $s0, {fl}($t7)", f"lw $t9, {st}($sp)", "sll $t6, $s0, 2", "addu $t6, $t6, $s0", "sll $t6, $t6, 3", "addu $t0, $t9, $t6", "sw $s0, 4($t0)",
            f"lw $t3, {st2}($sp)", f"lw $t5, {fl2}($t3)", "addiu $t8, $t5, 1", f"sw $t8, {fl2}($t3)"]


def variants(rng):
    st, fl = rng.choice(SP), rng.choice(NUMS)
    same = rng.random() < .85
    st2, fl2 = (st, fl) if same else (rng.choice(SP), rng.choice(NUMS))
    left = target_asm(st, fl, st, fl)
    right = cand_asm(st2, fl2, st2, fl2)
    if rng.random() < .1:
        left.pop(rng.randrange(len(left)))
    if rng.random() < .1:
        right.pop(rng.randrange(len(right)))
    rows = []
    for k in range(max(len(left), len(right))):
        l = left[k] if k < len(left) else None
        r = right[k] if k < len(right) else None
        if l and rng.random() < .3:
            l = "  " + l.replace(", ", ",  ")
        rows.append([f"{k:x}", l, r])
    t, o, c = "temp", "owner", "count"
    decl = rng.choice(["    register s32 temp;\n", "    register s32 temp;\n", "    s32 temp;\n", ""])
    stmt = f"    temp = owner->count;\n    owner->slots[temp].id = temp;\n"
    if rng.random() < .08:
        stmt += stmt
    if rng.random() < .1:
        stmt = stmt.replace("    owner->", "    /* c */ owner->", 1)
    upd = rng.choice(["    owner->count += 1;\n", "    owner->count += 1;\n", "    owner->count += 2;\n"])
    mid = rng.choice(["", "    foo(owner);\n"])
    body = decl + (upd + mid + stmt if rng.random() < .1 else stmt + mid + upd)
    sig = rng.choice(["struct Owner *owner", "Owner *owner", "s32 a, Foo * owner", "s32 owner"])
    src = f"void {NAME}({sig}) {{\n{body}}}\n"
    header = rng.choice(["", "", "#define count 3\n", "volatile s32 count;\n", "int __repair_owner;\n", "#define zz 1\n"])
    return [src, NAME if rng.random() < .96 else "other", header, rows]


FUNCTIONS = {"measured_ido_index_update.variants": variants}
