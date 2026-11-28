"""Generators for measured_null_iteration_store.variants: a null-checked loop entry in m2c C and the measured edge rows."""
VALS = ["0x10", "0x14", "8", "0x4", "12", "2", "0x60"]


def hw(base, off):
    return f"(*(s16 *)((char *)({base}) + {off}))"


def rows(rng, p, good):
    edge = ["move $s1, $v0", "beql $s1, $zero, .L9", "addiu $s2, $s2, 1", f"lw $v1, {p['io']}($s1)", f"addiu $a0, $zero, {p['arg']}",
            f"addiu $a1, $zero, {p['value']}", f"sh $zero, {p['zero']}($s1)", f"jal {p['call']}", f"sh $a1, {p['field']}($s1)",
            f"addiu $a2, $v0, {p['bonus']}", f"sh $a2, {p['rf']}($v1)"]
    if not good:
        r = rng.random()
        if r < .3:
            edge[3] = f"lw $v1, {rng.choice(VALS)}($s1)"
        elif r < .5:
            edge[7] = "jal other"
        elif r < .7:
            edge[0] = "move $s1, $v1"
        elif r < .85:
            edge.pop(rng.randrange(1, len(edge)))
        else:
            edge[1] = "beq $s1, $zero, .L9"
    out = [[rng.choice(["i", ""]), e if rng.random() > .1 else "  " + e.replace(", ", ",  "), ""] for e in edge]
    if rng.random() < .3:
        out.insert(0, ["", "nop", ""])
    return out


def variants(rng):
    p = dict(io=rng.choice(VALS), arg=rng.choice(VALS), value=rng.choice(VALS), zero=rng.choice(VALS), call=rng.choice(["func_80001000", "alloc"]),
             field=rng.choice(VALS), bonus=rng.choice(VALS), rf=rng.choice(VALS))
    obj, inner, cnt = rng.choice([("temp_s1", "temp_v1", "var_s2"), ("o", "i", "n")])
    ctype = rng.choice(["s32", "int", "u32", "s16"])
    brk = rng.choice([""] * 12 + ["if (x) { break; }", "continue;"])
    decl = rng.choice([f"    {ctype} {cnt};\n", f"    {ctype} {cnt};\n"] * 5 + [""])
    loop = (f"    do {{\n        {obj} = f2({rng.choice(['a', 'a, b', ''])});\n"
            f"        if ({obj} != NULL) {{\n            {inner} = (*(void **)((char *)({obj}) + {p['io']}));\n"
            f"            {hw(obj, p['zero'])} = 0;\n            {hw(inner, p['rf'])} = (s16) ({p['call']}({p['arg']}) + {p['bonus']});\n"
            f"            {hw(obj, p['field'])} = {p['value']};\n        }}\n        {brk}\n        {cnt} += 1;\n    }} while ({cnt} < 4);\n")
    if rng.random() < .1:
        loop = loop.replace("            {", "            // c\n            {", 1)
    if rng.random() < .05:
        loop = loop.replace(" != NULL", " != 0")
    if rng.random() < .1:
        loop = loop.replace("        if", "      if", 1) if rng.random() < .5 else loop.replace("    do {", "x; do {", 1)
    sp = rng.choice(["", "\n"])
    src = f"void f(void) {{\n{decl}{sp}{loop}}}\n"
    if rng.random() < .04:
        src = src.replace("f2(", "goto f2(")
    r = rng.random()
    rr = rows(rng, p, rng.random() < .85)
    if r < .05:
        src = src.replace("NULL", "")
    return [src, "f", rr]


FUNCTIONS = {"measured_null_iteration_store.variants": variants}
