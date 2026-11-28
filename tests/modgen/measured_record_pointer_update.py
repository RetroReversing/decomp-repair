"""Generators for measured_record_pointer_update (tests/module_diff.py): the test's record update with random mutations of the
source, the rows and the header."""


def variants(rng):
    g = rng.choice(["ctx", "gCtx"])
    tmp = rng.choice(["previous", "prev"])
    owner = rng.choice(["arg", "owner"])
    slot, dest, flag = rng.choice([("8", "C", "0"), ("8", "C", "0"), ("10", "14", "0"), ("8", "C", "4")])
    flagval = rng.choice(["1", "1", "0x1", "2"])
    src = rng.choice(["4"] * 12 + ["0x4"] * 3 + ["04"])
    ty = "__repair_record_" + g
    cast = f"(({ty}*){g})"
    lines = [f"{tmp} = {cast}->field_{slot};", f"{cast}->field_{slot} = {owner};",
             f"{cast}->field_{dest} = (s32) M2C_FIELD({tmp}, s32 *, {src});", f"{cast}->field_{flag} = {flagval};",
             f"unlock(state, {tmp});"]
    r = rng.random()
    if r < .06:
        lines[3] = lines[3].replace(f"field_{flag}", f"field_{slot}")
    elif r < .1:
        lines[2] = lines[2].replace("(s32) ", "")
    elif r < .14:
        lines[0] = "/* retain */ " + lines[0]
    elif r < .17:
        lines.insert(2, "other();")
    elif r < .2:
        lines[4] = f"unlock(state, x);"
    elif r < .23:
        lines[0] = lines[0] + " // c"
    ext = rng.choice([f"extern void *{g};"] * 12 + [f"extern volatile void *{g};", f"extern int {g};"])
    decl = rng.choice([f"    void *{tmp};"] * 12 + [f"    int *{tmp};"])
    own = rng.choice([f"void update(void *{owner}) {{"] * 12 + [f"void update(int {owner}) {{"])
    body = "\n    ".join(["s32 state;" if rng.random() > .1 else "", decl.strip(), "state = lock();"] + lines)
    srcs = f"{ext}\ntypedef struct {{ short field_0; }} {ty};\n{own}\n    {body}\n}}\n"
    if rng.random() < .05:
        srcs += f"\n#define {tmp} 1\n"
    if rng.random() < .05:
        srcs = srcs.replace("volatile ", "")
    # rows
    tflag = "" if flag == "0" else flag
    T = [f"lui $a0, %hi({g})", f"lw $a0, %lo({g})($a0)", f"sw $s0, {slot_text(slot)}($a0)", f"lw $a1, {slot_text(slot)}($a0)",
         f"addiu $v1, $zero, {flagval}", f"sh $v1, {tflag}($a0)", f"lw $v1, {src}($a1)", f"sw $v1, {slot_text(dest)}($a0)",
         "jal unlock", "move $a0, $v0"]
    C = [f"lui $a0, %hi({g})", f"lw $a0, %lo({g})($a0)", f"lw $a1, {slot_text(slot)}($a0)", f"sw $s0, {slot_text(slot)}($a0)",
         f"lw $a2, {src}($a1)", f"addiu $v1, $zero, {flagval}", f"sh $v1, {tflag}($a0)", f"sw $a2, {slot_text(dest)}($a0)"]
    q = rng.random()
    if q < .06:
        C = T[:8]
    elif q < .1:
        C[4] = C[4].replace(src, "8")
    elif q < .14:
        T[7] = T[7].replace("sw $v1", "sw $v0")
    elif q < .17:
        T = [x.replace("  ", " ") for x in T]
    elif q < .2:
        C[0] = C[0].replace(g, "zz")
    rows = [("r", T[i], C[i] if i < len(C) else "") for i in range(len(T))]
    if rng.random() < .1:
        rows = [(m, "  " + a.replace(" ", "  "), b) for m, a, b in rows]
    header = rng.choice([""] * 10 + [f"#define {g} q", f"#define {owner} q"])
    return [srcs, rng.choice(["update"] * 20 + ["nope"]), header, rows]


def slot_text(h):
    return {"8": "8", "C": "0xc", "10": "0x10", "14": "0x14", "4": "4"}[h]


FUNCTIONS = {"measured_record_pointer_update.variants": variants}
