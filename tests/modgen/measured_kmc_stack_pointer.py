"""Generators for measured_kmc_stack_pointer (tests/module_diff.py): the test's frame-record shape, varied."""
WIDTH = {"f32": 4, "s32": 4, "u8": 1, "s16": 2, "u32": 4}


def layout(members):
    off = 0
    out = {}
    for t, n, dim in members:
        w = 4 if t == "ptr" else WIDTH[t]
        off = (off + w - 1) // w * w
        out[n] = off
        off += w * (dim or 1)
    return out, (off + 3) // 4 * 4


def variants(rng):
    ind = rng.choice(["    ", "    ", "  "])  # the struct sits at four spaces in the pattern; the block indent below varies
    nfields = rng.randint(1, 4)
    names = rng.sample(["x", "y", "z", "w", "pad", "k"], nfields)
    members = [(rng.choice(["f32", "f32", "f32", "s32", "u8", "s16"]), n, rng.choice([None] * 6 + [2, 3])) for n in names]
    if rng.random() < .9:
        members[0] = ("f32", names[0], None)
    members.append(("ptr", "record", None))
    fields, size = layout(members)
    target = rng.choice(names) if rng.random() < .15 else names[0]
    ttype = next(t for t, n, d in members if n == target)
    tdim = next(d for t, n, d in members if n == target)
    vec = rng.choice(["vector", "p", "v0"])
    obj = rng.choice(["frame", "sp", "rec"])
    u, d = rng.randint(0, 2), rng.randint(0, 2)
    rows_i = rng.choice(["        ", "        ", "      ", "    "])
    decl_lines = "".join("        %s %s%s;\n" % (t if t != "ptr" else "void *volatile", n, "[%d]" % dm if dm else "") if t == "ptr"
                         else "        %s %s%s;\n" % (t, n, "[%d]" % dm if dm else "") for t, n, dm in members)
    carrier = rng.random() < .9
    stmts = ["a = first(state);", "a = second(a);", "%s.%s = a;" % (obj, names[0]), "rotate(&%s.%s);" % (obj, names[0]), "b = c + 1;", "other(a);",
             "x = 1;", "goto done;", "return;"]
    pre = [rng.choice(stmts[:6] if rng.random() < .93 else stmts) for _ in range(rng.randint(1, 8))]
    pre.append(rng.choice(["rotate(&%s.x);" % obj, "call(a);", "call(a, 1);"] * 4 + ["z = 3;"]))
    I = rows_i
    body = "void example(void)\n{\n    struct {\n%s    } %s;\n" % (decl_lines.replace("        ", "        "), obj)
    body = body.replace("        ", "        ")
    body += "    %s%s *%s;\n" % ("", ttype if rng.random() < .9 else "f32", vec)
    body += "    if (ready()) {\n"
    if carrier:
        body += "%svoid *state = %s.record;\n" % (I, obj)
    body += "%sf32 a;\n" % I
    for p in pre:
        body += I + p + "\n"
    body += "%s%s = &%s.%s;\n" % (I, vec, obj, target)
    for _ in range(u):
        body += "%sconsume(%s);\n" % (I, vec)
    for _ in range(d):
        body += "%scopy(a, %s, %s);\n" % (I, vec, vec)
    if carrier:
        body += "%sstate = %s.record;\n%sconsume(state);\n" % (I, obj, I)
    body += "    }\n}\n"
    reloads = u + d
    if rng.random() < .15:
        reloads += rng.choice([-1, 1])
    toff = fields[target]
    address = rng.choice([0x10, 0x18, 0x20, 8])
    gap = rng.choice([0, 4, 8, 12, 16] * 4 + [20, 2, 6])
    spill = address - toff + size + gap
    spell = rng.choice([hex(spill), str(spill)]) if rng.random() < .98 else "0%d" % spill
    a_i, a_c = rng.choice(["$a3", "$v0"]), rng.choice(["$t0", "$t1"])
    rows = [["r", "addiu %s, $sp, %s" % (a_i, hex(address)), "addiu %s, $sp, %s" % (a_c, hex(address))],
            ["r", "sw %s, %s($sp)" % (a_i, spell), "sw %s, %s($sp)" % (a_c, spell)]]
    rows = [[k, o, n] for k, o, n in rows]
    for _ in range(max(0, reloads)):
        rows.append([" ", "lw $a0, %s($sp)" % spell, "lw $a0, %s($sp)" % spell])
    if rng.random() < .1 and rows:
        rows.append([" ", "sw $a1, %s($sp)" % spell, "sw $a1, %s($sp)" % spell])
    if rng.random() < .04:
        rows.append(["r", "move $v0, $a0", "move $v0, $a1"])
    if rng.random() < .15:
        rows.insert(0, [" ", "nop", "nop"])
    if rng.random() < .05:
        rows[0][2] = "addiu %s, $sp, %s" % (a_c, hex(address + 4))
    return [body, "example" if rng.random() < .97 else "nope", [tuple(r) for r in rows]]


FUNCTIONS = {"measured_kmc_stack_pointer.variants": variants}
