"""Generators for measured_relocated_indices (tests/module_diff.py): the two shapes of tests/test_measured_relocated_indices.py
(a word array scaled twice; two byte sums swapped), built from random registers, shifts and symbols, with a share of
mutated rows, sources and `changed` lists so each refusal branch answers too."""
REGS = ["$v0", "$v1", "$a0", "$a1", "$at", "$t0"]


def mutate(rng, lines):
    lines = list(lines)
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        i = rng.randrange(len(lines))
        k = rng.random()
        if k < .4:
            lines[i] = lines[i].replace(rng.choice(["$v0", "$v1", "$a1", "$at"]), rng.choice(REGS), 1)
        elif k < .7:
            lines[i] = lines[i] + rng.choice(["", "", " "])
        elif k < .85:
            lines.insert(i, "nop")
        else:
            lines[i] = "sll $v1, $v1, " + rng.choice(["3", "5", "0x6", "9"])
    return lines


def shape_a(rng):
    t, r, f = rng.choice([("table", "result", "fallback"), ("a", "b", "c"), ("table", "table", "fallback")])
    ext = "".join(f"extern M2C_UNK {n};\n" for n in dict.fromkeys([t, r, f]))
    if rng.random() < .1:
        ext = ext.replace("M2C_UNK", "u8", 1)
    s = [2, 4, 4] if rng.random() < .8 else [rng.randint(0, 5), rng.randint(0, 5), rng.randint(0, 5)]
    body = (f"    s32 value;\n    value = *(&{t} + ((i + 1) * 4));\n    *(&{r} + (i * 16)) = value;\n"
            f"    *(&{r} + ((i + 1) * 16)) = &{f};\n")
    if rng.random() < .1:
        body = body.replace("(i * 16)", "")
    if rng.random() < .1:
        body = body.replace("= value;", "== value;")
    if rng.random() < .1:
        body = body.replace("*(&result", "*(&result2")
    src = f"{ext}void update(s32 i) {{\n{body}}}\n"
    rg = rng.choice([("$v0", "$v1"), ("$a0", "$a1")])
    A, B = rg
    target = [f"sll {A}, {A}, {s[0]}", f"lui {B}, %hi({t})", f"addu {B}, {B}, {A}", f"lw {B}, %lo({t})({B})",
              f"sll {A}, {A}, {s[1]}", f"lui $at, %hi({r})", f"addu $at, $at, {A}", f"sw {B}, %lo({r})($at)",
              f"sll {B}, {B}, {s[2]}", f"lui {A}, %hi({f})", f"addiu {A}, {A}, %lo({f})",
              f"lui $at, %hi({r})", f"addu $at, $at, {B}", rng.choice(["j .Lexit", "nop"]), f"sw {A}, %lo({r})($at)"]
    cand = list(target)
    for i, reg, k in ((0, A, 0), (4, A, 1), (8, B, 2)):
        cand[i] = f"sll {reg}, {reg}, {s[k] + (2 if rng.random() < .93 else 1)}"
    return src, mutate(rng, target) if rng.random() < .3 else target, mutate(rng, cand) if rng.random() < .3 else cand


def shape_b(rng):
    o, c, r = rng.choice([("origin", "column", "row"), ("o", "c", "r")])
    off = rng.choice([12, 16])
    sc, sr = rng.choice([(4, 7), (2, 3)])
    src = (f"extern M2C_UNK {o};\nextern u8 {c};\nextern u8 {r};\nvoid update(void *record) {{\n"
           f"    M2C_FIELD(record, void **, 12) = (void *) (({c} << {sc}) + (({r} << {sr}) + &{o}));\n}}")
    if rng.random() < .1:
        src = src.replace(f"extern u8 {c};", f"extern u16 {c};")
    target = [f"lui $a1, %hi({c})", f"lbu $a1, %lo({c})($a1)", f"sll $a1, $a1, {sc}",
              f"lui $v0, %hi({r})", f"lbu $v0, %lo({r})($v0)", f"sll $v0, $v0, {sr}",
              f"lui $v1, %hi({o})", f"addiu $v1, $v1, %lo({o})", "addu $v0, $v0, $v1", "addu $a1, $a1, $v0", f"sw $a1, {off}($a2)"]
    cand = [f"lui $a1, %hi({r})", f"lbu $a1, %lo({r})($a1)", f"sll $a1, $a1, {sr + 2}",
            f"lui $v0, %hi({c})", f"lbu $v0, %lo({c})($v0)", f"sll $v0, $v0, {sc + 2 if rng.random() < .9 else 6}", *target[6:]]
    return src, mutate(rng, target) if rng.random() < .25 else target, mutate(rng, cand) if rng.random() < .25 else cand


def args(rng):
    src, target, cand = (shape_a if rng.random() < .55 else shape_b)(rng)
    n = min(len(target), len(cand))
    rows = [[rng.randint(0, 3), target[i], cand[i]] for i in range(n)]
    changed = [i for i in range(n) if target[i] != cand[i]]
    r = rng.random()
    if r < .08:
        changed = changed[:1]
    elif r < .13:
        changed = changed + [n + 3]
    elif r < .16:
        changed = [-1] + changed
    header = rng.choice(["", "", "", "extern u8 table;\n", "#define x 1\n"])
    return [src, "update" if rng.random() < .95 else "g", header, rows, changed]


FUNCTIONS = {"measured_relocated_indices.variants": args}
