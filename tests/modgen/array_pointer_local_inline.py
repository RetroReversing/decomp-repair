"""Generators for array_pointer_local_inline (tests/module_diff.py): `s16 *tbl; tbl = (s16 *) D_x;` over `extern u16 D_x[];`."""
from . import common

TYPES = ["u16", "s16", "u8", "s32", "f32"]


def variants(rng):
    sym, local = rng.choice(["D_80001000", "D_x", "tbl_data"]), rng.choice(["tbl", "p", "q"])
    elem, own = rng.choice(TYPES), rng.choice(TYPES)
    ext = rng.choice([f"extern {elem} {sym}[];", f"extern const {elem} {sym}[4];", f"extern {elem} {sym};", f"extern {elem} {sym}[2]; ", f" extern {elem} {sym} [ ] ;"])
    pre = ext + "\n"
    decl = rng.choice([f"    {own} *{local};", f"    {own} * {local};", f"    {own} *{local} = 0;", f"    {own} {local};", ""])
    setting = rng.choice([f"    {local} = ({rng.choice(TYPES)} *) {sym};", f"    {local} = {sym};", f"    {local} = &{sym}[0];", f"    {local} = & {sym} [ 0 ];",
                          f"    {local} = &{sym}[1];", f"    {local} = {local};", f"    {local} == {sym};"])
    uses = []
    for _ in range(rng.randint(0, 4)):
        uses.append("    " + rng.choice([
            f"x = (({rng.choice(TYPES)} *) {local})[i];", f"y = {local}[j];", f"z = (({rng.choice(TYPES)} *) {local}) [0];", f"f(&{local});",
            f"{local}++;", f"{local} += 2;", f"w = *{local};", f"v = {local}->a;", f"u = obj.{local};", f"g({local});", f"{local} = 0;",
            f"x = ((({elem} *) {local}))[i];", f"if (({local}) == 0) {{}}", f"k = (({own} *) {local})[2] + {local}[3];"]))
    order = rng.random()
    lines = [decl, setting] + uses if order < .85 else [decl] + uses + [setting]
    if rng.random() < .3:
        lines.insert(rng.randint(0, len(lines)), "    // " + local + " note")
    body = "\n".join(l for l in lines if l or rng.random() < .1)
    fn = "func_80001000"
    src = pre + f"void {fn}(void) {{\n" + body + "\n}\n"
    if rng.random() < .2:
        src += common.c_text(rng, 4)
    return [src, rng.choice([fn] * 9 + ["missing"])]


FUNCTIONS = {"array_pointer_local_inline.variants": variants}
