"""Generators for measured_draft_shapes (tests/module_diff.py): the three measured MIPS shapes (indexed byte bias, masked list index, recursive accumulator) with mutations."""
from . import common


def rows_of(target, candidate):
    return [["r", row, candidate[i]] if i in candidate else [" ", row, row] for i, row in enumerate(target)]


def byte_bias(rng):
    idx, tab, direct, left, right = (rng.choice(["5", "0x5", "6"]), rng.choice(["12", "0xC", "8"]), rng.choice(["4", "0x4"]), rng.choice(["3", "0x3"]), rng.choice(["8", "0x8"]))
    shift = rng.choice([4, 4, 4, 3, 1, 8, 9, 0])
    bias = rng.choice([64, 64, 1, 255, 256, 0])
    scale = (1 << shift) if rng.random() < .93 else 16
    a, b = rng.choice([("left", "right"), ("left", "right"), ("p", "q"), ("left", "left")])
    value = f"M2C_FIELD(((M2C_FIELD({a}, u8 *, {idx}) * {scale}) + M2C_FIELD({b}, s32 *, {tab})), u8 *, {right}) + (M2C_FIELD(M2C_FIELD({a}, void **, {direct}), u8 *, {left}) - {bias});"
    source = f"s32 update(void *{a}, void *{b}) {{\n    s32 value;\n    value = {value}\n    return value;\n}}"
    if rng.random() < .1:
        source = source.replace(f"void *{b})", f"void *{a})", 1)
    target = [f"lbu $v1, {idx}($a0)", f"lw $v0, {tab}($a1)", f"lw $a0, {direct}($a0)", f"sll $v1, $v1, {shift}", "addu $v1, $v1, $v0",
              f"lbu $v0, {left}($a0)", f"lbu $v1, {right}($v1)", f"addiu $v0, $v0, -{bias}", "addu $v1, $v1, $v0"]
    candidate = {0: f"lbu $v0, {idx}($a0)", 1: f"lw $v1, {tab}($a1)", 3: f"sll $v0, $v0, {shift}", 4: "addu $v0, $v0, $v1",
                 5: f"lbu $v1, {right}($v0)", 6: f"lbu $v0, {left}($a0)", 7: f"addiu $v1, $v1, -{bias}"}
    if rng.random() < .15:
        candidate[rng.choice(list(candidate))] = rng.choice(["nop", "addu $v0, $v0, $v0"])
    extra = [[" ", "jr $ra", "jr $ra"], [" ", "nop", "nop"]][: rng.randint(0, 2)]
    if rng.random() < .05:
        extra = [["r", "nop", "nop"]]
    rows = rows_of(target, candidate) + extra
    if rng.random() < .08:
        rows = rows[:rng.randint(5, 9)]
    return [source, "update", rng.choice(["", "s32 x;"]), rows, ""]


def masked_loop(rng):
    mask = rng.choice(["255", "255", "127", "0xFF"])
    amask = mask if rng.random() < .9 else "255"
    field = rng.choice([12, 12, 16])
    flag = rng.choice([2, 2, 4])
    nxt = rng.choice([4, 8])
    formal = rng.choice(["index", "arg0"])
    source = f'''void update(s32 {formal}) {{
    s32 count;
    void *node;
    node = head;
    count = 0;
    if (node != NULL) {{
loop:
        if ((count & {mask}) == ({formal} & {mask})) {{
            M2C_FIELD(node, s32 *, {field}) = (s32) (M2C_FIELD(node, s32 *, {field}) | {flag});
            return;
        }}
        node = M2C_FIELD(node, void **, {nxt});
        count += 1;
        if (node == NULL) {{
        }} else {{
            goto loop;
        }}
    }}
}}
'''
    first = rng.choice(["move $a1, $zero", "move $a1, $zero", "addu $a1, $zero, $zero"])
    target = ["lw $v1, 4($v0)", "beqz $v1, .Lend", first, f"andi $a0, $a0, {amask}",
              f"andi $v0, $a1, {amask}", "bne $v0, $a0, .Lnext", "nop", f"lw $v0, {field}($v1)",
              f"ori $v0, $v0, {flag}", "j .Lend", f"sw $v0, {field}($v1)", f"lw $v1, {nxt}($v1)",
              "bnez $v1, .Lloop", "addiu $a1, $a1, 1", "jr $ra", "nop"]
    labels = {4: ".Lloop:\n", 11: ".Lnext:\n", 14: ".Lend:\n"}
    if rng.random() < .1:
        labels.pop(rng.choice(list(labels)))
    asm = "\n".join(f'{labels.get(i, "")}/* {i*4:06X} {0x80000000+i*4:08X} 00000000 */ {op}' for i, op in enumerate(target))
    if rng.random() < .1:
        asm = asm.replace("andi $a0, $a0, " + amask, ".Lmask:\nandi $a0, $a0, " + amask).replace("bnez $v1, .Lloop", "bnez $v1, .Lmask")
    candidate = {3: "andi $v1, $a2, 255"} if rng.random() < .9 else {3: "andi $a0, $a0, 255"}
    if rng.random() < .1:
        source = source.replace("goto loop", "goto elsewhere")
    if rng.random() < .05:
        asm = ""
    return [source, "update", rng.choice(["", "", "s32 __repair_masked_index;"]), rows_of(target, candidate), asm]


def recursion(rng):
    getter, alloc, rel = rng.choice([("count_items", "reserve", "release"), ("get_n", "alloc", "free_it"), ("count_items", "count_items", "release")])
    name = "update"
    ext = f"s32 {getter}(); /* extern */\n" if rng.random() < .92 else f"s32 {getter}();\n"
    order = rng.random() < .5
    tail = (f"            added = count + {name}(context);\n            release_PLACE" if False else "")
    if order:
        inner = f"            added = count + {name}(context);\n            result = added;\n            {rel}(block);\n"
    else:
        inner = f"            added = count + {name}(context);\n            {rel}(block);\n            result = added;\n"
    source = f'''{ext}s32 {name}(s32 context) {{
    s32 added;
    s32 count;
    s32 block;
    s32 result;
    count = {getter}();
    result = count;
    if (count != 0) {{
        block = {alloc}(context, count);
        result = count;
        if (block != 0) {{
{inner}        }}
    }}
    return result;
}}
'''
    target = ["addiu $sp, $sp, -32", "sw $s1, 20($sp)", "move $s1, $a0", "sw $ra, 28($sp)", "sw $s2, 24($sp)",
              f"jal {getter}", "sw $s0, 16($sp)", "move $s0, $v0", "beqz $s0, .Lexit", "move $v0, $s0",
              "move $a0, $s1", f"jal {alloc}", "move $a1, $s0", "move $s2, $v0", "beqz $s2, .Lexit", "move $v0, $s0",
              f"jal {name}", "move $a0, $s1", "addu $s0, $s0, $v0", f"jal {rel}", "move $a0, $s2",
              "move $v0, $s0", "lw $ra, 28($sp)", "jr $ra", "addiu $sp, $sp, 32"]
    if rng.random() < .1:
        target[rng.randint(0, 21)] = rng.choice(["nop", "move $s3, $s3"])
    if rng.random() < .08:
        target = target[:rng.randint(15, 22)]
    candidate = {18: "addu $v0, $s0, $v0"} if rng.random() < .93 else {}
    header = rng.choice(["", "", "", "s32 count_items(void);"])
    if rng.random() < .08:
        source = source.replace("return result;", "return result + block;")
    return [source, name, header, rows_of(target, candidate), ""]


def args(rng):
    k = rng.random()
    if k < .3:
        return byte_bias(rng)
    if k < .65:
        return masked_loop(rng)
    return recursion(rng)


FUNCTIONS = {"measured_draft_shapes.variants": args}
