"""Generators for later_local_operations (tests/module_diff.py): `parse` and `subtotal_type` with fixed stand-ins for the two callbacks the
real caller (later_local_repairs) supplies. The stand-in tables are the same in rust/src/modules/later_local_operations.rs (`standin_type`,
`standin_name`)."""
from decomprepair import later_local_operations as module

TYPES = {"int": (32, True), "s32": (32, True), "u32": (32, False), "unsigned int": (32, False), "u8": (8, False), "s16": (16, True), "s64": (64, True)}
NAMES = {"a": (32, False), "b": (32, True), "c": (16, False), "d": (64, True)}
OPS = ["+", "-", "&", "|", "^", "<<", ">>"]
ASSIGN = ["=", "+=", "-=", "&=", "|=", "^=", "<<=", ">>="]
NUMS = ["1", "5", "0x10", "31", "32", "7u", "0xFFFFFFFF", "0x80000000", "4294967296", "3UL", "2LL", "0", "077"]


def _type(t, spelling=False):
    return TYPES.get(" ".join(t.split()))


def _resolve(value, spelling=False):
    return NAMES.get(value)


def parse_gen(rng):
    name = rng.choice(["x", "y", "a", "b"])
    name2 = rng.choice(["a", "b", "c", "d", "e"])
    kind = rng.random()
    nl = rng.choice(["", "\n", " "])
    if kind < .35:
        text = f"{name} {rng.choice(ASSIGN)} {name2} {rng.choice(OPS)} {rng.choice([name2, 'c', rng.choice(NUMS)])};{nl}"
    elif kind < .55:
        text = f" {name} {rng.choice(ASSIGN)} {rng.choice([name2, rng.choice(NUMS)])} ;{nl}"
    else:
        callee = rng.choice(["foo", "bar"])
        args = rng.choice(["", "a", "a, b", "a,b ", "a + 1", "f(a)", "a, "])
        text = f"{name} = {callee}({args});{nl}"
    rtype = rng.choice(["int", "u32", "s16", "unsigned int", "char", "void", "u8 *", "s64"])
    decl = f"{rtype} foo(int a, int b);"
    decls = [decl]
    if rng.random() < .3:
        decls.append(rng.choice(["extern u32 foo(u32 a);", "int bar(...);", "extern int bar(int x);", "int foo(...);", "s32 foo();"]))
    if rng.random() < .1:
        decls = []
    if rng.random() < .1:
        decls = ["/* int foo(); */"]
    return [text, "\n".join(decls)]


def subtotal_gen(rng):
    operator = rng.choice(OPS + ["", "call"])
    compound = rng.choice(ASSIGN)
    left = rng.choice(["a", "b", "c", "d", "e", rng.choice(NUMS)])
    right = rng.choice(["", "", "a", "b", "c", "d", rng.choice(NUMS)])
    if operator == "call":
        compound, left, right = "=", "", ""
    elif operator == "":
        right = ""
    expression = f"{left} {operator} {right}"
    call = rng.choice([0, 32, 32, 8])
    old = rng.choice([0, 32, 32, 32, 16, 8])
    return [rng.choice(["x", "y"]), compound, expression, operator, left, right, call, rng.random() < .5, old, rng.random() < .5,
            rng.choice(["int", "u32", "unsigned int"])]


def parse_py(text, context):
    result = module.parse(text, context, _type)
    if result is None:
        return None
    return (result.name, result.compound, result.expression, result.operator, result.left, result.right, result.call_type)


def subtotal_py(name, compound, expression, operator, left, right, call_bits, call_signed, old_bits, old_signed, spelling):
    assignment = module.Assignment(name, compound, expression, operator, left, right, (call_bits, call_signed) if call_bits else None)
    return module.subtotal_type(assignment, (old_bits, old_signed) if old_bits else None, _resolve, spelling)


FUNCTIONS = {"later_local_operations.parse": parse_gen, "later_local_operations.subtotal_type": subtotal_gen}
WRAPPERS = {"later_local_operations.parse": parse_py, "later_local_operations.subtotal_type": subtotal_py}
