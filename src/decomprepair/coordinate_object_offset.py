"""Retain the byte offset of a real indexed object across drawing calls.

A MIPS O1 function reused the offset into an object array after a coordinate
call. Retaining that offset, while still reading the object after each call,
reduced a linked diagnostic from 655 to 620. The paired coordinate scope is
matching scaffolding; the offset and subsequent field reads have real uses.
"""
import re

from . import integer_abi
from .csource import _blank
from .integer_repair_support import IDENT, edit, view
from .paired_coordinate_address import _byte_record_index, _definitions
from .pattern_repairs import close
from .pointer_pair_repairs import qualified_types

FAMILY = 'coordinate_object_offset'


def variants(source, name, header='', flags=None):
    flags = flags.split() if isinstance(flags, str) else list(flags or ())
    if '-mgp32' not in flags or any(x.startswith(('-D', '-include', '-imacros', '-Wp,', '-Xpreprocessor', '@', '-mgp64'))
                                    or (x.startswith('-mabi') and x not in ('-mabi=32', '-mabi=o32')) for x in flags):
        return []
    clean = _blank(source)
    context = clean + '\n' + _blank(header)
    if re.search(r'(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|setjmp|longjmp)\b', clean):
        return []
    if re.search(r'(?m)^\s*#\s*(?:include|import)\b', _blank(header)):
        return []
    part = view(source, name)
    if not part:
        return []
    macros = _definitions(context)
    if ({'u8', 'u32'} & (macros.keys() | qualified_types(context))
            or integer_abi.scalar('u8', context, 'mips') != (8, False)
            or integer_abi.scalar('u32', context, 'mips') != (32, False)):
        return []
    active = clean[clean.rfind('}', 0, part.opening) + 1:part.end]
    if re.search(r'\b__repair_object_offset\b', context):
        return []
    pattern = re.compile(r'\{\s*u32\s+__repair_coord_offset(?:_\d+)?\s*,')
    out = []
    for hit in pattern.finditer(clean, part.opening, part.end):
        end = close(clean, hit.start(), '{', '}')
        if not end:
            continue
        coord = clean[hit.start():end]
        index_hit = re.search(rf'__repair_coord_offset(?:_\d+)?\s*=\s*\(u32\)\s*({IDENT}\s*\.\s*{IDENT})\s*\*\s*4\s*;', coord)
        if not index_hit:
            continue
        index = index_hit[1]
        if not _byte_record_index(index, clean, _blank(header), macros, active):
            continue
        macro, field = re.findall(IDENT, index)
        obj = re.fullmatch(rf'\s*({IDENT})\s*\[\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\]\s*', macros[macro][1], re.I)
        if not obj:
            continue
        array = macros[obj[1]][1].strip()
        decl = re.search(rf'\bextern\s+({IDENT})\s+{re.escape(array)}\s*\[\s*\]\s*;', clean)
        if not decl:
            continue
        record, param = decl[1], obj[2]
        # Do not let a local declaration hide either type used by the rewrite.
        hidden = '|'.join(map(re.escape, (record, 'u8', 'u32')))
        if re.search(rf'\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)(?:{hidden})\s*(?=[;=,\[)]|$)', active):
            continue
        if any(n != macro and re.search(rf'\b{re.escape(param)}\b', body or '')
               for n, (_, body) in macros.items()):
            continue
        # The parameter must not escape or change: calls may otherwise change the index.
        if re.search(rf'(?:&\s*\b{re.escape(param)}\b|\b{re.escape(param)}\s*(?:[+\-*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*\b{re.escape(param)}\b)', active):
            continue
        # Exactly two ordinary call statements follow, with repeated field reads in the second.
        cursor = end
        for _ in range(2):
            call = re.match(rf'\s*({IDENT})\s*\(', clean[cursor:part.end])
            if not call or call[1] in macros or call[1] in ('if', 'while', 'for', 'switch'):
                break
            opening = cursor + call.end() - 1
            finish = close(clean, opening, '(', ')')
            if not finish:
                break
            semi = re.match(r'\s*;', clean[finish:part.end])
            if not semi:
                break
            cursor = finish + semi.end()
        else:
            span = clean[hit.start():cursor]
            if (set(re.findall(IDENT, span)) & macros.keys()) - {macro}:
                continue
            access = re.compile(rf'\b{re.escape(macro)}\s*\.\s*{re.escape(field)}\b')
            uses = list(access.finditer(span))
            if len(uses) < 3 or uses[0].start() >= end - hit.start() or any(u.start() < end - hit.start() for u in uses[1:]):
                continue
            replacement = f'(({record} *)((u8 *){array} + __repair_object_offset))->{field}'
            body = edit(source[hit.start():cursor], [(u.start(), u.end(), replacement) for u in uses])
            code = (f'{{ u32 __repair_object_offset = ({param} & 0xFFFF) * sizeof({record}); '
                    f'{body} }}')
            out.append((FAMILY, edit(source, [(hit.start(), cursor, code)])))
    return out[:6]


REPAIR = {'families': (FAMILY,), 'variants': variants, 'needs': ('source', 'name', 'header', 'flags'),
          'archs': ('mips',)}
