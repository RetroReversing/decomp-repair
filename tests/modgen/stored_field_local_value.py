"""Generators for stored_field_local_value (tests/module_diff.py): `obj->nodes = nodes = ...;` then a later `node = obj->nodes;`."""
from . import common

FIELDS = ["obj->nodes", "p->list", "this->head", "a->b"]
LOCALS = ["nodes", "node", "cur", "tmp"]


def store(rng, field, local):
    return rng.choice([f"{field} = {local} = header + offset;", f"{field} = {local};", f"{field}={local}=f(1);", f"{field} = {local} = {local} + 1;",
                       f"{field} == {local};", f"{field} = {local} = x == y;"])


def mid(rng, field, local):
    return rng.choice([f"{local} = 0;", f"{local}++;", f"{field} = 3;", f"{field} += 2;", f"x->y = 1;", "if (c) {", "} else {", "}", "f();",
                       f"{local} == 1;", f"y = {field} + {local};", f"{field} <<= 1;", "else {", "} else if (d) {", "/* else */"])


def read(rng, field):
    return rng.choice([f"node = {field};", f"y = {field};", f"z = {field} ;", f"k = {field} + 1;", f"w = ({field});", f"q == {field};"])


def variants(rng):
    field, local = rng.choice(FIELDS), rng.choice(LOCALS)
    lines = ["    " + store(rng, field, local)]
    for _ in range(rng.randint(0, 4)):
        lines.append("    " + mid(rng, field, local))
    lines.append("    " + read(rng, field))
    if rng.random() < .4:
        lines.append("    " + read(rng, field))
    if rng.random() < .3:
        lines.append(common.c_text(rng, 4))
    pre = "int g;\n" if rng.random() < .2 else ""
    fn = "func_80001000"
    head = rng.choice([f"void {fn}(Obj *obj) {{", f"void {fn}(Obj *obj)\n{{", f"void {fn}(Obj *obj);"])
    return [pre + head + "\n" + "\n".join(lines) + "\n}\n", rng.choice([fn] * 9 + ["missing"])]


FUNCTIONS = {"stored_field_local_value.variants": variants}
