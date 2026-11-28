"""Generators for measured_ido_byte_cursor (tests/module_diff.py): the send loop of the module's test and its rows, varied."""
from . import common

SOURCE = """void send_header(Header *header, s32 size, s32 type) {
    u32 sent;
    Header *cursor;
    cursor = header;
    header->rev = 2;
    sent = 0;
    if (size != 0) {
        do {
            sent += send(cursor + sent, size - sent, 8);
        } while (sent < (u32) size);
    }
}
"""
TARGET = ["lw $t2, 0x2c($sp)", "lw $t1, 0x28($sp)", "lw $t3, 0x34($sp)", "addiu $a2, $zero, 8", "addu $a0, $t1, $t2", "jal send", "subu $a1, $t3, $t2"]
CANDIDATE = ["sll $t2, $t1, 2", "subu $t2, $t2, $t1", "sll $t2, $t2, 2", "addiu $a2, $zero, 8", "addu $a0, $t2, $t3"]


def variants(rng):
    src = SOURCE
    r = rng.random()
    if r < .08:
        src = src.replace("sent = 0;", "use(cursor);\n    sent = 0;")
    elif r < .14:
        src = src.replace("Header *cursor", "volatile Header *cursor")
    elif r < .2:
        src = src.replace("cursor = header;", "/* note */ cursor = header;")
    elif r < .25:
        src = src.replace("send(cursor", rng.choice(["recv(cursor", "send(header"]))
    elif r < .3:
        src = src.replace("u32 sent", "s32 sent")
    elif r < .34:
        src = src.replace("cursor = header;", "")
    elif r < .38:
        src = src.replace("void send_header", "int send_header")
    elif r < .42:
        src = src.replace("s32 type", "s16 type")
    if rng.random() < .1:
        src = src.replace("sent < (u32) size", "sent < size")
    if rng.random() < .08:
        src += "\n" + common.c_text(rng, 5)
    tgt = list(TARGET)
    if rng.random() < .1:
        tgt[rng.randrange(7)] = rng.choice(["nop", "addiu $a2, $zero, 4", "jal other"])
    if rng.random() < .1:
        tgt[0] = "lw $t2, 44($sp)" if rng.random() < .5 else "lw $t2, 0x2c($sp) "
    cand = list(CANDIDATE)
    if rng.random() < .1:
        cand[rng.randrange(5)] = "nop"
    n = rng.choice([40] * 8 + [29, 30, 55, 56, 35])
    rows = [("r", tgt[i] if i < len(tgt) else rng.choice(["nop", ""]), cand[i] if i < len(cand) else rng.choice(["nop", ""])) for i in range(n)]
    header = rng.choice([""] * 7 + ["#define cursor x", "#undef Header", "#define Other 1"])
    return [src, rng.choice(["send_header"] * 9 + ["nope"]), header, rows]


FUNCTIONS = {"measured_ido_byte_cursor.variants": variants}
