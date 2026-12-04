"""Generators for measured_kmc_message_thread (tests/module_diff.py): the source and 38 rows of tests/test_measured_kmc_message_thread.py with random
role names, then mutations that break the stack evidence, the row count, the loop shape and the signature one at a time."""
from .common import mutate

SOURCE = '''void {fn}(void) {{
    M2C_UNK {client};
    M2C_UNK {messages};
    s32 {message};
    s32 (*{callback})(s32);
    void *{node};
    {create}(&{queue}, &{messages}, 8);
    {add}(&{client}, &{queue}, 3);
{loop}:
    {receive}(&{queue}, &{message}, 1);
    {node} = {head};
    if ({node} == NULL) {{ goto {loop}; }}
    do {{
        {callback} = M2C_FIELD({node}, s32 (**)(s32), 4);
        if (({callback} != NULL) && ({callback}({message}) != 0)) {{ goto {loop}; }}
        {node} = M2C_FIELD({node}, void **, 0);
    }} while ({node} != NULL);
    goto {loop};
}}'''


def rows_for(rng, fn):
    rows = [(' ', 'nop', 'nop')] * rng.choice([22, 22, 22, 21, 20, 18, 14])
    rows += [
        ('s', 'addiu $sp, $sp, -80', 'addiu $sp, $sp, -40'), ('s', 'addiu $a1, $sp, 32', 'addiu $a1, $sp, 16'),
        (' ', 'sw $ra, 76($sp)', 'sw $ra, 36($sp)'), (' ', 'jal create', 'jal create'), (' ', 'addiu $a2, $zero, 8', 'addiu $a2, $zero, 8'),
        (' ', 'addiu $a0, $sp, 16', 'addiu $a0, $sp, 20'), (' ', 'move $a1, $s0', 'move $a1, $s0'),
        (' ', 'jal add', 'jal add'), (' ', 'addiu $a2, $zero, 3', 'addiu $a2, $zero, 3'),
        ('s', 'addiu $a1, $sp, 64', 'addiu $a1, $sp, 24'), (' ', 'jal receive', 'jal receive'),
        (' ', 'addiu $a2, $zero, 1', 'addiu $a2, $zero, 1'), (' ', 'bnez $s0, 88', 'beqz $s0, 52'), (' ', 'nop', 'nop'),
        (' ', f'j {fn}+52', f'j {fn}+88'), (' ', 'nop', 'nop')]
    return rows


def args(rng):
    fn = rng.choice(["f", "f", "thread"])
    names = rng.choice([dict(client="client", messages="messages", message="message", callback="callback", node="node"),
                        dict(client="c", messages="m", message="msg", callback="cb", node="n"),
                        dict(client="c", messages="c", message="msg", callback="cb", node="n")])
    create, add, receive = rng.choice([("create", "add", "receive"), ("mk", "reg", "recv")])
    source = SOURCE.format(fn=fn, create=create, add=add, receive=receive, queue="queue", head="head", loop="loop", **names)
    source = mutate(rng, source, rounds=(0,) * 6 + (1, 2), edits=[
        ("&messages, 8", "&messages, 7"), ("!= 0)", "== 0)"), ("void *node", "volatile void *node"), ("(void)", "(int)"), ("void *", "void  *"),
        ("goto loop;", "goto loop; /* x */"), ("do {", "while (1) {"), ("4);", "8);"), ("NULL", "0"), ("    s32 message;\n", ""),
    ])
    rows = rows_for(rng, fn)
    def sw(x):
        return x.replace("jal create", f"jal {create}").replace("jal add", f"jal {add}").replace("jal receive", f"jal {receive}")
    rows = [(t, sw(l), sw(r)) for t, l, r in rows]
    k = rng.random()
    if k < .1:
        rows = rows[:-rng.randint(1, 4)]
    elif k < .15:
        rows[rng.randrange(len(rows))] = (' ', 'nop', 'move $t0, $t1')
    elif k < .2:
        rows = [(('s', l, r) if (t == 's' and rng.random() < .3) else (t, l.replace("-80", "-64"), r)) for t, l, r in rows]
    elif k < .25:
        rows = [(t, l.replace("+52", "+56"), r) for t, l, r in rows]
    elif k < .28:
        rows = [(t, l.replace("0x", ""), r) for t, l, r in rows]
    return [source, fn if rng.random() < .97 else "g", "", rows]


FUNCTIONS = {"measured_kmc_message_thread.variants": args}
