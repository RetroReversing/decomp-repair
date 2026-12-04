"""Generators for heap_span_drafts (tests/module_diff.py): the span-walk target assembly (sum and max variants, labels and numbers
varied and mutated) and the m2c draft that goes with it (header, flag, free and overhead numbers, hex spellings, other names)."""
import random

from . import common

ASM_SUM = """glabel f
addu $v1, $a0, $zero
lbu $v0, -{flag}($v1)
beqz $v0, {single}
addiu $a0, $a0, -{header}
addiu $a0, $a0, {header}
beqz $a0, {exit}
addu {sum}, $zero, $zero
{loop}:
lbu $v0, {free}($a0)
bnez $v0, {skip}
nop
lw $v0, 0($a0)
addiu $v0, $v0, -{header}
subu $v0, $v0, $a0
addu {sum}, {sum}, $v0
{skip}:
lw $a0, 0($a0)
beqz $a0, {exit}
nop
j {loop}
nop
{single}:
lw $v0, -{header}($v1)
subu $v0, $v0, $a0
addiu {sum}, $v0, -{overhead}
{exit}:
jr $ra
addu $v0, {sum}, $zero
endlabel f"""

ASM_MAX = ASM_SUM.replace("subu $v0, $v0, $a0\naddu {sum}, {sum}, $v0", "subu $v1, $v0, $a0\nsltu $v0, {sum}, $v1\nbnel $v0, $zero, {skip}\naddu {sum}, $v1, $zero")

SUM = ("{ret} f(void *{arg}) {{ {total_t} {total}; void *{base}; void *{cursor}; {base} = {arg} - {header}; "
       "if (M2C_FIELD({arg}, u8 *, -{flag}) != 0) {{ {cursor} = {base} + {header}; {total} = 0; if ({cursor} != NULL) {{ "
       "loop_{n}: if (M2C_FIELD({cursor}, u8 *, {free}) == 0) {{ {update} }} {cursor} = M2C_FIELD({cursor}, void **, 0); "
       "if ({cursor} != NULL) {{ goto loop_{n}; }} }} }} else {{ {total} = (M2C_FIELD({arg}, s32 *, -{header}) - {base}) - {overhead}; }} return {total}; }}")


def num(rng, value):
    return rng.choice([str(value), str(value), hex(value) if rng.random() < .5 else str(value), f"{value}U" if rng.random() < .1 else str(value)])


def case(rng):
    is_max = rng.random() < .5
    nums = dict(flag=rng.choice([1, 4, 8]), header=rng.choice([8, 16, 4, 12]), free=rng.choice([4, 5, 12]), overhead=rng.choice([16, 8, 4, 32]))
    labels = dict(single=".L1", exit=".L2", loop=".L3", skip=".L4")
    if rng.random() < .05:
        labels["skip"] = labels["loop"]
    asm = (ASM_MAX if is_max else ASM_SUM).format(sum=rng.choice(["$a1"] * 5 + ["$v1"]), **nums, **labels)
    if rng.random() < .15:
        asm = common.mutate(rng, asm, [("lbu $v0, -", "lbu $v1, -"), ("addu $v0, $a1", "addu $v0, $a2"), ("nop\nj", "nop\nb"), ("bnez $v0", "beqz $v0"), ("-16\n.L2", "-17\n.L2")], rounds=(1,))
    span = "span" if is_max else None
    names = rng.sample(["a", "b", "c", "d", "e", "span", "total", "cur"], 5)
    arg, total, base, cursor, spn = names
    if rng.random() < .05:
        cursor = arg
    pn = {k: num(rng, v) if rng.random() < .8 else str(v + 1 if rng.random() < .3 else v) for k, v in nums.items()}
    if rng.random() < .1:
        pn["flag"] = pn["flag"]
    distance = f"(M2C_FIELD({cursor}, void **, 0) - {pn['header']}) - {cursor}"
    if is_max:
        update = f"{spn} = {distance}; if ({total} < {spn}) {{ {total} = {spn}; }}"
    else:
        update = f"{total} += {distance};"
    body = SUM.format(ret="u32" if is_max else "s32", arg=arg, total=total, total_t="s32" if rng.random() < .8 else "u32", base=base, cursor=cursor, n=rng.randint(1, 9),
                      update=update, **pn)
    if is_max:
        body = body.replace("{ s32 " + total, "{ u32 " + spn + "; s32 " + total, 1).replace("{ u32 " + total, "{ u32 " + spn + "; u32 " + total, 1)
    body = body.replace("void *" + arg + ")", "void *" + arg + ")", 1)
    if rng.random() < .1:
        body = common.mutate(rng, body, [("void **", "void *"), ("goto loop_", "goto lp_"), (" != NULL", " != 0"), ("s32 *", "u32 *"), ("== 0", "!= 0"), ("(void *", "(u8 *"), ("- " + pn["header"], "+ " + pn["header"])], rounds=(1,))
    pre = rng.choice(["", "", "extern M2C_UNK x;\n", "s32 f();\n"])
    return pre + body + "\n", "f" if rng.random() < .97 else "g", asm, rng.choice(["", "", "", "s32 f(void);"])


def rewrite_args(rng):
    return list(case(rng))


def applies_args(rng):
    return [case(rng)[2] if rng.random() < .97 else ""]


FUNCTIONS = {"heap_span_drafts.rewrite": rewrite_args, "heap_span_drafts.applies": applies_args}
