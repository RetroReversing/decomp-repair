"""Generators for loop_table_slot_pointers (tests/module_diff.py): loops that read two pointer tables with one index."""
from . import common

HEAD = """typedef struct { short x, y, z; short pad; } Vert;
typedef struct { u16 v[4]; } Face;
extern @VT@ *VERTS[];
extern Face *FACES[];
extern Entry LIST[];
extern int COUNT;
"""

INDEXES = ["body->model", "body->model", "i", "body ->model", "LIST[i].m", "body->model + 1", "f(i)", "j = 2"]


def reads(rng, idx, forms):
    """Statement lines reading VERTS (vtx) and FACES (face) at idx in the given forms."""
    lines = []
    for var, table, form in forms:
        if form == "load":
            lines.append(f"{var} = {table}[{idx}];")
        elif form == "sum":
            lines.append(f"{var} = {table}[{idx}] {rng.choice(['+', '-'])} LIST[i].face;")
        elif form == "element":
            lines.append(f"{var} = &{table}[{idx}][LIST[i].face];")
        elif form == "staged_load":
            t = "Vert" if var == "vtx" else "Face"
            lines.append(f"{var} = ({t} *) &{table}[{idx}];")
            lines.append(f"{var} = *({t} **) {var};")
        elif form == "staged_sum":
            t = "Vert" if var == "vtx" else "Face"
            lines.append(f"{var} = ({t} *) &{table}[{idx}];")
            lines.append(f"{var} = *({t} **) {var} + 2;")
        elif form == "staged_elem":
            t = "Vert" if var == "vtx" else "Face"
            lines.append(f"{var} = ({t} *) &{table}[{idx}];")
            lines.append(f"{var} = &(*({t} **) {var})[LIST[i].face];")
        elif form == "bad":
            lines.append(rng.choice([f"{var} = {table}[{idx}] ? 1 : 2;", f"{var} = g({table}[{idx}]);", f"{var} += {table}[{idx}];", f"{var} = {table}[{idx}][1].x;"]))
    return lines


def source(rng):
    idx = rng.choice(INDEXES)
    ind = rng.choice(["    ", "\t"])
    forms = ["load", "sum", "element", "staged_load", "staged_sum", "staged_elem"] + ["bad"] * (1 if rng.random() < .15 else 0)
    vf = [("vtx", "VERTS", rng.choice(forms)), ("face", "FACES", rng.choice(forms))]
    rng.shuffle(vf)
    if rng.random() < .1:
        vf = [("vtx", "VERTS", "load"), ("face", "VERTS", "load")]
    if rng.random() < .1:
        vf = vf[:1]
    initialised = rng.random() < .3
    out = [HEAD.replace("@VT@", rng.choice(["Vert", "Vert", "void"])), "void walk(void) {", f"{ind}int i;", f"{ind}Body *body;", f"{ind}Face *face;", f"{ind}Vert *vtx;"]
    if rng.random() < .1:
        out.append(f"{ind}volatile int k;")
    loop = rng.choice(["for (i = 0; i < COUNT; i++) {", "while (i < 3) {", "do {", "if (i) {", "{"])
    out.append(f"{ind}{loop}")
    if rng.random() < .7:
        out.append(f"{ind*2}body = LIST[i].body;")
    if initialised and rng.random() < .7:
        out.append(f"{ind*2}Vert *vs = VERTS[{idx}];")
        out.append(f"{ind*2}const Face *fs = FACES[{idx}];" if rng.random() < .5 else f"{ind*2}int n;")
    for line in [l for var, table, form in vf for l in reads(rng, idx, [(var, table, form)])]:
        out.append(ind * 2 + line)
        if rng.random() < .1:
            out.append("")
    out.append(f"{ind*2}use(vtx, face);")
    out.append(f"{ind}}}")
    if rng.random() < .1:
        out.append(common.c_text(rng, 4))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["walk"] * 19 + ["w2"])]


FUNCTIONS = {"loop_table_slot_pointers.variants": variants}
