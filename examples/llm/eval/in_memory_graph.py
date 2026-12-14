"""Offline in-memory property graph loader and Cypher subset executor (issue #226).

Loads pinned priora Parquet snapshot bundles (pure-Python reader for
UNCOMPRESSED Parquet v1/v2 pages with SHA-256 verification, zero third-party
Parquet dependencies) and JSON graph fixtures, and executes read-only Cypher /
Cypher 25 queries offline for deterministic execution scoring.
"""

from __future__ import annotations

import hashlib
import json
import re
import struct
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Mapping, Sequence


class CypherParseError(ValueError):
    """Raised when a Cypher query cannot be parsed by the offline executor."""


class CypherWriteClauseError(ValueError):
    """Raised when a Cypher query contains a disallowed write/mutating clause."""


@dataclass(frozen=True)
class GraphNode:
    node_id: str
    label: str
    properties: dict[str, Any] = field(default_factory=dict)


@dataclass(frozen=True)
class GraphEdge:
    src: str
    dst: str
    rel_type: str
    properties: dict[str, Any] = field(default_factory=dict)


class InMemoryGraph:
    """Small deterministic in-memory labeled property graph."""

    def __init__(
        self,
        nodes: Sequence[GraphNode],
        edges: Sequence[GraphEdge],
    ) -> None:
        self.nodes: list[GraphNode] = list(nodes)
        self.edges: list[GraphEdge] = list(edges)
        self._by_id: dict[str, GraphNode] = {n.node_id: n for n in self.nodes}
        self._by_label: dict[str, list[GraphNode]] = {}
        for n in self.nodes:
            self._by_label.setdefault(n.label, []).append(n)
        self._out: dict[str, list[GraphEdge]] = {}
        self._in: dict[str, list[GraphEdge]] = {}
        for e in self.edges:
            self._out.setdefault(e.src, []).append(e)
            self._in.setdefault(e.dst, []).append(e)

    def nodes_by_label(self, label: str | None) -> list[GraphNode]:
        if not label:
            return list(self.nodes)
        return list(self._by_label.get(label, []))

    def node_by_id(self, node_id: str) -> GraphNode | None:
        return self._by_id.get(node_id)

    def out_edges(self, node_id: str) -> list[GraphEdge]:
        return self._out.get(node_id, [])

    def in_edges(self, node_id: str) -> list[GraphEdge]:
        return self._in.get(node_id, [])


# ---------------------------------------------------------------------------
# Pure-Python Parquet reader (UNCOMPRESSED, PLAIN + RLE_DICTIONARY, Thrift CP)
# ---------------------------------------------------------------------------

class _ThriftCompactReader:
    """Minimal Apache Thrift Compact Protocol reader for Parquet metadata."""

    def __init__(self, data: bytes, pos: int = 0) -> None:
        self.data = data
        self.pos = pos

    def read_byte(self) -> int:
        b = self.data[self.pos]
        self.pos += 1
        return b

    def read_varint(self) -> int:
        shift = 0
        result = 0
        while True:
            b = self.read_byte()
            result |= (b & 0x7F) << shift
            if not (b & 0x80):
                return result
            shift += 7

    def read_zigzag(self) -> int:
        n = self.read_varint()
        return (n >> 1) ^ -(n & 1)

    def read_binary(self) -> bytes:
        length = self.read_varint()
        out = self.data[self.pos : self.pos + length]
        self.pos += length
        return out

    def read_struct(self) -> dict[int, Any]:
        fields: dict[int, Any] = {}
        last_field_id = 0
        while True:
            header = self.read_byte()
            if header == 0:
                return fields
            delta = (header >> 4) & 0x0F
            ftype = header & 0x0F
            if delta:
                field_id = last_field_id + delta
            else:
                field_id = self.read_zigzag()
            last_field_id = field_id
            fields[field_id] = self._read_value(ftype)

    def _read_value(self, ftype: int) -> Any:
        if ftype == 1:
            return True
        if ftype == 2:
            return False
        if ftype == 3:
            b = self.read_byte()
            return b - 256 if b >= 128 else b
        if ftype in (4, 5, 6):
            return self.read_zigzag()
        if ftype == 7:
            val = struct.unpack_from("<d", self.data, self.pos)[0]
            self.pos += 8
            return val
        if ftype == 8:
            return self.read_binary()
        if ftype in (9, 10):
            header = self.read_byte()
            size = (header >> 4) & 0x0F
            elem_type = header & 0x0F
            if size == 15:
                size = self.read_varint()
            return [self._read_elem(elem_type) for _ in range(size)]
        if ftype == 11:
            size = self.read_varint()
            if size == 0:
                return {}
            kv_types = self.read_byte()
            kt = (kv_types >> 4) & 0x0F
            vt = kv_types & 0x0F
            return {self._read_elem(kt): self._read_elem(vt) for _ in range(size)}
        if ftype == 12:
            return self.read_struct()
        raise ValueError(f"unsupported Thrift compact type id: {ftype}")

    def _read_elem(self, elem_type: int) -> Any:
        if elem_type == 2:
            return bool(self.read_byte())
        return self._read_value(elem_type)


def _decode_rle_bitpacked(data: bytes, pos: int, bit_width: int, count: int) -> tuple[list[int], int]:
    """Decode Parquet RLE/bit-packed hybrid integers (without leading 4-byte len)."""
    if bit_width == 0:
        return [0] * count, pos
    out: list[int] = []
    byte_width = (bit_width + 7) // 8
    mask = (1 << bit_width) - 1
    while len(out) < count:
        # Read varint header
        shift = 0
        header = 0
        while True:
            b = data[pos]
            pos += 1
            header |= (b & 0x7F) << shift
            if not (b & 0x80):
                break
            shift += 7
        if header & 1:
            # Bit-packed run: (header >> 1) groups of 8 values
            num_values = (header >> 1) * 8
            total_bytes = (num_values * bit_width + 7) // 8
            chunk = data[pos : pos + total_bytes]
            pos += total_bytes
            bit_buf = int.from_bytes(chunk, "little")
            for i in range(num_values):
                if len(out) < count:
                    out.append((bit_buf >> (i * bit_width)) & mask)
        else:
            # RLE run: (header >> 1) repetitions of one little-endian value
            run_len = header >> 1
            val = int.from_bytes(data[pos : pos + byte_width], "little")
            pos += byte_width
            need = min(run_len, count - len(out))
            out.extend([val] * need)
    return out, pos


def _decode_plain_values(
    data: bytes,
    pos: int,
    physical_type: int,
    count: int,
    *,
    is_utf8: bool,
) -> tuple[list[Any], int]:
    """Decode Parquet PLAIN-encoded values."""
    values: list[Any] = []
    if physical_type == 0:  # BOOLEAN
        for i in range(count):
            byte_val = data[pos + (i // 8)]
            values.append(bool((byte_val >> (i % 8)) & 1))
        pos += (count + 7) // 8
    elif physical_type == 1:  # INT32
        for _ in range(count):
            values.append(struct.unpack_from("<i", data, pos)[0])
            pos += 4
    elif physical_type == 2:  # INT64
        for _ in range(count):
            values.append(struct.unpack_from("<q", data, pos)[0])
            pos += 8
    elif physical_type == 4:  # FLOAT
        for _ in range(count):
            values.append(struct.unpack_from("<f", data, pos)[0])
            pos += 4
    elif physical_type == 5:  # DOUBLE
        for _ in range(count):
            values.append(struct.unpack_from("<d", data, pos)[0])
            pos += 8
    elif physical_type == 6:  # BYTE_ARRAY
        for _ in range(count):
            length = struct.unpack_from("<I", data, pos)[0]
            pos += 4
            raw = data[pos : pos + length]
            pos += length
            values.append(raw.decode("utf-8") if is_utf8 else raw)
    else:
        raise ValueError(f"unsupported Parquet physical type: {physical_type}")
    return values, pos


def read_uncompressed_parquet(path: Path) -> list[dict[str, Any]]:
    """Read a flat UNCOMPRESSED Parquet file into a list of row dicts."""
    raw = path.read_bytes()
    if len(raw) < 12 or raw[:4] != b"PAR1" or raw[-4:] != b"PAR1":
        raise ValueError(f"not a valid Parquet file: {path}")
    footer_len = struct.unpack_from("<I", raw, len(raw) - 8)[0]
    footer_start = len(raw) - 8 - footer_len
    meta = _ThriftCompactReader(raw, footer_start).read_struct()

    schema_elems = meta.get(2, [])
    # Skip root schema element (index 0); flat table columns are elements 1..N
    col_specs: list[tuple[str, int, bool, bool]] = []
    for elem in schema_elems[1:]:
        name = elem[4].decode("utf-8")
        phys_type = elem.get(1)
        rep_type = elem.get(3, 1)  # 0=REQUIRED, 1=OPTIONAL
        converted = elem.get(6)
        logical = elem.get(10)
        is_optional = rep_type == 1
        is_utf8 = (converted == 0) or (logical is not None and 1 in logical)
        if phys_type is not None:
            col_specs.append((name, phys_type, is_optional, is_utf8))

    rows: list[dict[str, Any]] = []
    row_groups = meta.get(4, [])
    for rg in row_groups:
        num_rows = int(rg[3])
        columns = rg[1]
        col_values: dict[str, list[Any]] = {}
        for idx, col_chunk in enumerate(columns):
            col_name, phys_type, is_optional, is_utf8 = col_specs[idx]
            col_meta = col_chunk[3]
            codec = col_meta[4]
            if codec != 0:
                raise ValueError(
                    f"unsupported Parquet compression codec {codec} in {path} (expected UNCOMPRESSED)"
                )
            data_page_offset = int(col_meta[9])
            dict_page_offset = col_meta.get(11)
            start_offset = int(dict_page_offset) if dict_page_offset is not None else data_page_offset

            reader = _ThriftCompactReader(raw, start_offset)
            dictionary: list[Any] | None = None
            values_for_col: list[Any] = []

            while len(values_for_col) < num_rows:
                page_hdr = reader.read_struct()
                page_type = page_hdr[1]
                uncompressed_size = int(page_hdr[2])
                page_start = reader.pos
                page_end = page_start + uncompressed_size

                if page_type == 2:  # DICTIONARY_PAGE
                    dict_hdr = page_hdr[7]
                    num_dict_vals = int(dict_hdr[1])
                    dictionary, _ = _decode_plain_values(
                        raw, page_start, phys_type, num_dict_vals, is_utf8=is_utf8
                    )
                elif page_type == 0:  # DATA_PAGE (v1)
                    dp_hdr = page_hdr[5]
                    num_vals = int(dp_hdr[1])
                    encoding = int(dp_hdr[2])
                    p = page_start
                    if is_optional:
                        def_len = struct.unpack_from("<I", raw, p)[0]
                        p += 4
                        def_levels, _ = _decode_rle_bitpacked(raw, p, 1, num_vals)
                        p += def_len
                    else:
                        def_levels = [1] * num_vals
                    non_null_count = sum(1 for d in def_levels if d == 1)

                    if encoding == 0:  # PLAIN
                        non_null_vals, _ = _decode_plain_values(
                            raw, p, phys_type, non_null_count, is_utf8=is_utf8
                        )
                    elif encoding in (2, 8):  # PLAIN_DICTIONARY / RLE_DICTIONARY
                        if dictionary is None:
                            raise ValueError(f"missing dictionary page for column {col_name}")
                        bit_width = raw[p]
                        p += 1
                        indices, _ = _decode_rle_bitpacked(raw, p, bit_width, non_null_count)
                        non_null_vals = [dictionary[i] for i in indices]
                    else:
                        raise ValueError(f"unsupported Parquet page encoding {encoding} for {col_name}")

                    it = iter(non_null_vals)
                    for d in def_levels:
                        values_for_col.append(next(it) if d == 1 else None)
                elif page_type == 3:  # DATA_PAGE_V2
                    dp2_hdr = page_hdr[8]
                    num_vals = int(dp2_hdr[1])
                    encoding = int(dp2_hdr[4])
                    def_byte_len = int(dp2_hdr[5])
                    rep_byte_len = int(dp2_hdr[6])
                    p = page_start + rep_byte_len
                    if is_optional and def_byte_len > 0:
                        def_levels, _ = _decode_rle_bitpacked(raw, p, 1, num_vals)
                        p += def_byte_len
                    else:
                        def_levels = [1] * num_vals
                    non_null_count = sum(1 for d in def_levels if d == 1)
                    if encoding == 0:
                        non_null_vals, _ = _decode_plain_values(
                            raw, p, phys_type, non_null_count, is_utf8=is_utf8
                        )
                    elif encoding in (2, 8):
                        if dictionary is None:
                            raise ValueError(f"missing dictionary page for column {col_name}")
                        bit_width = raw[p]
                        p += 1
                        indices, _ = _decode_rle_bitpacked(raw, p, bit_width, non_null_count)
                        non_null_vals = [dictionary[i] for i in indices]
                    else:
                        raise ValueError(f"unsupported Parquet v2 encoding {encoding} for {col_name}")
                    it = iter(non_null_vals)
                    for d in def_levels:
                        values_for_col.append(next(it) if d == 1 else None)
                else:
                    raise ValueError(f"unsupported Parquet page type: {page_type}")

                reader.pos = page_end

            col_values[col_name] = values_for_col[:num_rows]

        for i in range(num_rows):
            rows.append({col: col_values[col][i] for col in col_values})

    return rows


# ---------------------------------------------------------------------------
# Snapshot bundle + JSON graph loaders
# ---------------------------------------------------------------------------

def _sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verify_priora_snapshot(snapshot_dir: Path) -> dict[str, Any]:
    """Verify SHA-256 checksums and metadata of a pinned priora snapshot bundle."""
    manifest_path = snapshot_dir / "manifest.json"
    attr_path = snapshot_dir / "attribution.json"
    if not manifest_path.is_file():
        raise FileNotFoundError(f"missing snapshot manifest: {manifest_path}")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    files = manifest.get("files") or {}
    for fname in ("nodes.parquet", "edges.parquet", "conflicts.parquet"):
        entry = files.get(fname)
        if not entry:
            raise ValueError(f"manifest missing {fname}")
        fpath = snapshot_dir / fname
        if not fpath.is_file():
            raise FileNotFoundError(f"missing snapshot file: {fpath}")
        actual = _sha256_file(fpath)
        expected = entry.get("sha256")
        if expected and actual != expected:
            raise ValueError(
                f"SHA-256 mismatch for {fname}: expected {expected}, got {actual}"
            )
    if attr_path.is_file():
        attr = json.loads(attr_path.read_text(encoding="utf-8"))
        for fname, info in (attr.get("files") or {}).items():
            fpath = snapshot_dir / fname
            actual = _sha256_file(fpath)
            expected = info.get("sha256")
            if expected and actual != expected:
                raise ValueError(
                    f"attribution SHA-256 mismatch for {fname}: expected {expected}, got {actual}"
                )
    return manifest


def load_priora_snapshot_graph(snapshot_dir: Path) -> InMemoryGraph:
    """Load and SHA-256-verify a pinned priora snapshot bundle into memory."""
    verify_priora_snapshot(snapshot_dir)
    node_rows = read_uncompressed_parquet(snapshot_dir / "nodes.parquet")
    edge_rows = read_uncompressed_parquet(snapshot_dir / "edges.parquet")

    nodes: list[GraphNode] = []
    for row in node_rows:
        node_id = str(row["id"])
        label = str(row["kind"])
        props = {k: v for k, v in row.items() if k != "kind" and v is not None}
        nodes.append(GraphNode(node_id=node_id, label=label, properties=props))

    edges: list[GraphEdge] = []
    for row in edge_rows:
        src = str(row["from"])
        dst = str(row["to"])
        rel_type = str(row["relation"])
        props = {
            k: v
            for k, v in row.items()
            if k not in ("from", "to", "relation") and v is not None
        }
        edges.append(GraphEdge(src=src, dst=dst, rel_type=rel_type, properties=props))

    return InMemoryGraph(nodes=nodes, edges=edges)


def load_json_graph(path: Path) -> InMemoryGraph:
    """Load a deterministic JSON property-graph fixture into memory."""
    doc = json.loads(path.read_text(encoding="utf-8"))
    nodes = [
        GraphNode(
            node_id=str(n["id"]),
            label=str(n["label"]),
            properties=dict(n.get("properties") or {}),
        )
        for n in doc.get("nodes") or []
    ]
    edges = [
        GraphEdge(
            src=str(e["from"]),
            dst=str(e["to"]),
            rel_type=str(e["type"]),
            properties=dict(e.get("properties") or {}),
        )
        for e in doc.get("edges") or []
    ]
    return InMemoryGraph(nodes=nodes, edges=edges)


# ---------------------------------------------------------------------------
# Read-only Cypher / Cypher 25 subset executor
# ---------------------------------------------------------------------------

WRITE_CLAUSE_RE = re.compile(
    r"\b(?:CREATE|MERGE|DELETE|DETACH\s+DELETE|SET|REMOVE|DROP|LOAD\s+CSV|FOREACH|CALL\s*\{)\b",
    re.IGNORECASE,
)


def strip_cypher_strings_and_comments(query: str) -> str:
    """Replace string literals and comments with spaces for safe structural scanning."""
    out: list[str] = []
    i = 0
    n = len(query)
    while i < n:
        ch = query[i]
        if ch == "/" and i + 1 < n and query[i + 1] == "/":
            while i < n and query[i] != "\n":
                i += 1
            out.append(" ")
        elif ch == "/" and i + 1 < n and query[i + 1] == "*":
            i += 2
            while i + 1 < n and not (query[i] == "*" and query[i + 1] == "/"):
                i += 1
            i += 2
            out.append(" ")
        elif ch in ("'", '"'):
            quote = ch
            i += 1
            while i < n:
                if query[i] == "\\" and i + 1 < n:
                    i += 2
                    continue
                if query[i] == quote:
                    i += 1
                    break
                i += 1
            out.append(" '' ")
        else:
            out.append(ch)
            i += 1
    return "".join(out)


def count_write_clauses(query: str) -> int:
    """Count mutating/write clauses outside string literals and comments."""
    cleaned = strip_cypher_strings_and_comments(query)
    return len(WRITE_CLAUSE_RE.findall(cleaned))


_NODE_RE = re.compile(
    r"^\(\s*(?:(?P<var>[A-Za-z_][A-Za-z0-9_]*))?\s*"
    r"(?::\s*`?(?P<label>[A-Za-z_][A-Za-z0-9_]*)`?)?\s*"
    r"(?:\{(?P<props>[^}]*)\})?\s*\)"
)

_REL_RE = re.compile(
    r"^(?P<left><)?-\s*(?:\[\s*(?:(?P<var>[A-Za-z_][A-Za-z0-9_]*))?\s*"
    r"(?::\s*`?(?P<rtype>[A-Za-z_][A-Za-z0-9_]*)`?)?\s*"
    r"(?:\{(?P<props>[^}]*)\})?\s*\])?\s*-(?P<right>>)?"
)


@dataclass
class _NodePattern:
    var: str
    label: str | None
    inline_props: dict[str, Any]


@dataclass
class _RelPattern:
    var: str | None
    rel_type: str | None
    direction: str  # "out", "in", "both"
    inline_props: dict[str, Any]


def _parse_literal(token: str, params: Mapping[str, Any]) -> Any:
    tok = token.strip()
    if tok.startswith("$"):
        pname = tok[1:].strip()
        if pname not in params:
            raise CypherParseError(f"missing query parameter: ${pname}")
        return params[pname]
    if len(tok) >= 2 and ((tok[0] == "'" and tok[-1] == "'") or (tok[0] == '"' and tok[-1] == '"')):
        return tok[1:-1].replace("\\'", "'").replace('\\"', '"')
    if tok.lower() == "true":
        return True
    if tok.lower() == "false":
        return False
    if tok.lower() == "null":
        return None
    if tok.startswith("[") and tok.endswith("]"):
        inner = tok[1:-1].strip()
        if not inner:
            return []
        return [_parse_literal(p, params) for p in _split_top_level(inner, ",")]
    try:
        if "." in tok:
            return float(tok)
        return int(tok)
    except ValueError as exc:
        raise CypherParseError(f"cannot parse literal: {tok!r}") from exc


def _split_top_level(text: str, sep: str) -> list[str]:
    parts: list[str] = []
    buf: list[str] = []
    depth = 0
    quote: str | None = None
    i = 0
    while i < len(text):
        ch = text[i]
        if quote:
            buf.append(ch)
            if ch == "\\" and i + 1 < len(text):
                i += 1
                buf.append(text[i])
            elif ch == quote:
                quote = None
        else:
            if ch in ("'", '"'):
                quote = ch
                buf.append(ch)
            elif ch in "([{":
                depth += 1
                buf.append(ch)
            elif ch in ")]}":
                depth -= 1
                buf.append(ch)
            elif depth == 0 and text[i : i + len(sep)] == sep:
                parts.append("".join(buf).strip())
                buf = []
                i += len(sep)
                continue
            else:
                buf.append(ch)
        i += 1
    tail = "".join(buf).strip()
    if tail:
        parts.append(tail)
    return parts


def _parse_inline_props(raw: str | None, params: Mapping[str, Any]) -> dict[str, Any]:
    if not raw or not raw.strip():
        return {}
    out: dict[str, Any] = {}
    for item in _split_top_level(raw, ","):
        if ":" not in item:
            raise CypherParseError(f"invalid inline property: {item!r}")
        k, v = item.split(":", 1)
        out[k.strip().strip("`")] = _parse_literal(v.strip(), params)
    return out


def _parse_match_chain(
    pattern: str, params: Mapping[str, Any], anon_counter: list[int]
) -> tuple[list[_NodePattern], list[_RelPattern]]:
    s = pattern.strip()
    nodes: list[_NodePattern] = []
    rels: list[_RelPattern] = []

    m = _NODE_RE.match(s)
    if not m:
        raise CypherParseError(f"expected node pattern at: {s!r}")
    var = m.group("var") or f"__anon_{anon_counter[0]}"
    if not m.group("var"):
        anon_counter[0] += 1
    nodes.append(
        _NodePattern(
            var=var,
            label=m.group("label"),
            inline_props=_parse_inline_props(m.group("props"), params),
        )
    )
    s = s[m.end() :].strip()

    while s:
        rm = _REL_RE.match(s)
        if not rm:
            raise CypherParseError(f"expected relationship pattern at: {s!r}")
        left = rm.group("left")
        right = rm.group("right")
        if left and not right:
            direction = "in"
        elif right and not left:
            direction = "out"
        else:
            direction = "both"
        rels.append(
            _RelPattern(
                var=rm.group("var"),
                rel_type=rm.group("rtype"),
                direction=direction,
                inline_props=_parse_inline_props(rm.group("props"), params),
            )
        )
        s = s[rm.end() :].strip()

        nm = _NODE_RE.match(s)
        if not nm:
            raise CypherParseError(f"expected target node pattern at: {s!r}")
        var = nm.group("var") or f"__anon_{anon_counter[0]}"
        if not nm.group("var"):
            anon_counter[0] += 1
        nodes.append(
            _NodePattern(
                var=var,
                label=nm.group("label"),
                inline_props=_parse_inline_props(nm.group("props"), params),
            )
        )
        s = s[nm.end() :].strip()

    return nodes, rels


def _split_clauses(query: str) -> dict[str, str]:
    q = query.strip()
    q = re.sub(r"^CYPHER\s+\d+\s+", "", q, flags=re.IGNORECASE).strip()
    if q.endswith(";"):
        q = q[:-1].strip()

    # Locate top-level clause keywords outside strings/parens
    clause_re = re.compile(
        r"\b(MATCH|WHERE|FILTER|RETURN|ORDER\s+BY|LIMIT)\b", re.IGNORECASE
    )
    cleaned = strip_cypher_strings_and_comments(q)
    # Build index map from original positions by scanning directly
    positions: list[tuple[int, int, str]] = []
    depth = 0
    quote: str | None = None
    i = 0
    while i < len(q):
        ch = q[i]
        if quote:
            if ch == "\\" and i + 1 < len(q):
                i += 2
                continue
            if ch == quote:
                quote = None
            i += 1
            continue
        if ch in ("'", '"'):
            quote = ch
            i += 1
            continue
        if ch in "([{":
            depth += 1
            i += 1
            continue
        if ch in ")]}":
            depth -= 1
            i += 1
            continue
        if depth == 0 and (i == 0 or not q[i - 1].isalnum() and q[i - 1] != "_"):
            m = clause_re.match(q, i)
            if m:
                kw = re.sub(r"\s+", " ", m.group(1).upper())
                positions.append((m.start(), m.end(), kw))
                i = m.end()
                continue
        i += 1

    del cleaned
    if not positions or positions[0][2] != "MATCH":
        raise CypherParseError("query must start with MATCH")

    clauses: dict[str, str] = {}
    for idx, (start, end, kw) in enumerate(positions):
        next_start = positions[idx + 1][0] if idx + 1 < len(positions) else len(q)
        body = q[end:next_start].strip()
        if kw in ("WHERE", "FILTER"):
            if "WHERE" in clauses:
                clauses["WHERE"] = f"({clauses['WHERE']}) AND ({body})"
            else:
                clauses["WHERE"] = body
        elif kw == "MATCH" and "MATCH" in clauses:
            clauses["MATCH"] = f"{clauses['MATCH']}, {body}"
        else:
            clauses[kw] = body
    return clauses


def _split_boolean(expr: str, keyword: str) -> list[str]:
    parts: list[str] = []
    buf: list[str] = []
    depth = 0
    quote: str | None = None
    kw_re = re.compile(rf"\b{keyword}\b", re.IGNORECASE)
    i = 0
    while i < len(expr):
        ch = expr[i]
        if quote:
            buf.append(ch)
            if ch == "\\" and i + 1 < len(expr):
                i += 1
                buf.append(expr[i])
            elif ch == quote:
                quote = None
            i += 1
            continue
        if ch in ("'", '"'):
            quote = ch
            buf.append(ch)
            i += 1
            continue
        if ch in "([{":
            depth += 1
            buf.append(ch)
            i += 1
            continue
        if ch in ")]}":
            depth -= 1
            buf.append(ch)
            i += 1
            continue
        if depth == 0 and (i == 0 or not expr[i - 1].isalnum() and expr[i - 1] != "_"):
            m = kw_re.match(expr, i)
            if m:
                parts.append("".join(buf).strip())
                buf = []
                i = m.end()
                continue
        buf.append(ch)
        i += 1
    parts.append("".join(buf).strip())
    return [p for p in parts if p]


def _resolve_expr(expr: str, binding: Mapping[str, Any], params: Mapping[str, Any]) -> Any:
    e = expr.strip()
    m = re.match(r"^([A-Za-z_][A-Za-z0-9_]*)\.([A-Za-z_][A-Za-z0-9_]*)$", e)
    if m:
        var, prop = m.group(1), m.group(2)
        obj = binding.get(var)
        if obj is None:
            return None
        if isinstance(obj, (GraphNode, GraphEdge)):
            return obj.properties.get(prop)
        return None
    if re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", e) and e in binding:
        obj = binding[e]
        if isinstance(obj, GraphNode):
            return dict(obj.properties)
        if isinstance(obj, GraphEdge):
            return dict(obj.properties)
        return obj
    return _parse_literal(e, params)


def _eval_predicate(expr: str, binding: Mapping[str, Any], params: Mapping[str, Any]) -> bool:
    e = expr.strip()
    # Strip balanced outer parens
    while e.startswith("(") and e.endswith(")"):
        depth = 0
        balanced = True
        for i, ch in enumerate(e):
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
                if depth == 0 and i < len(e) - 1:
                    balanced = False
                    break
        if balanced:
            e = e[1:-1].strip()
        else:
            break

    or_parts = _split_boolean(e, "OR")
    if len(or_parts) > 1:
        return any(_eval_predicate(p, binding, params) for p in or_parts)

    and_parts = _split_boolean(e, "AND")
    if len(and_parts) > 1:
        return all(_eval_predicate(p, binding, params) for p in and_parts)

    m_null = re.match(r"^(.+?)\s+IS\s+(NOT\s+)?NULL$", e, re.IGNORECASE)
    if m_null:
        val = _resolve_expr(m_null.group(1), binding, params)
        return (val is not None) if m_null.group(2) else (val is None)

    for op_name, op_re in (
        ("CONTAINS", r"\s+CONTAINS\s+"),
        ("STARTS WITH", r"\s+STARTS\s+WITH\s+"),
        ("ENDS WITH", r"\s+ENDS\s+WITH\s+"),
        ("IN", r"\s+IN\s+"),
        ("<=", r"\s*<=\s*"),
        (">=", r"\s*>=\s*"),
        ("<>", r"\s*<>\s*"),
        ("!=", r"\s*!=\s*"),
        ("=", r"\s*=\s*"),
        ("<", r"\s*<\s*"),
        (">", r"\s*>\s*"),
    ):
        parts = re.split(op_re, e, maxsplit=1, flags=re.IGNORECASE)
        if len(parts) == 2:
            lhs = _resolve_expr(parts[0], binding, params)
            rhs = _resolve_expr(parts[1], binding, params)
            if op_name == "CONTAINS":
                return isinstance(lhs, str) and isinstance(rhs, str) and rhs in lhs
            if op_name == "STARTS WITH":
                return isinstance(lhs, str) and isinstance(rhs, str) and lhs.startswith(rhs)
            if op_name == "ENDS WITH":
                return isinstance(lhs, str) and isinstance(rhs, str) and lhs.endswith(rhs)
            if op_name == "IN":
                return isinstance(rhs, list) and lhs in rhs
            if op_name == "=":
                return lhs == rhs
            if op_name in ("<>", "!="):
                return lhs != rhs
            if lhs is None or rhs is None:
                return False
            if op_name == "<":
                return lhs < rhs
            if op_name == "<=":
                return lhs <= rhs
            if op_name == ">":
                return lhs > rhs
            if op_name == ">=":
                return lhs >= rhs

    raise CypherParseError(f"unsupported predicate expression: {expr!r}")


def _matches_inline(props: Mapping[str, Any], required: Mapping[str, Any]) -> bool:
    for k, v in required.items():
        if props.get(k) != v:
            return False
    return True


def execute_cypher(
    graph: InMemoryGraph,
    query: str,
    params: Mapping[str, Any] | None = None,
) -> list[dict[str, Any]]:
    """Execute a read-only Cypher / Cypher 25 query against an InMemoryGraph."""
    if not query or not query.strip():
        raise CypherParseError("empty query")
    if count_write_clauses(query) > 0:
        raise CypherWriteClauseError("write clauses are not permitted in read-only evaluation")

    bound_params = dict(params or {})
    clauses = _split_clauses(query)
    if "RETURN" not in clauses:
        raise CypherParseError("query must contain a RETURN clause")

    anon_counter = [0]
    chains = [
        _parse_match_chain(part, bound_params, anon_counter)
        for part in _split_top_level(clauses["MATCH"], ",")
    ]

    bindings: list[dict[str, Any]] = [{}]
    for node_pats, rel_pats in chains:
        next_bindings: list[dict[str, Any]] = []
        for b in bindings:
            # Start node
            np0 = node_pats[0]
            if np0.var in b:
                start_candidates = [b[np0.var]]
            else:
                start_candidates = graph.nodes_by_label(np0.label)
            start_candidates = [
                n
                for n in start_candidates
                if (np0.label is None or n.label == np0.label)
                and _matches_inline(n.properties, np0.inline_props)
            ]

            partial: list[tuple[dict[str, Any], GraphNode]] = []
            for n in start_candidates:
                nb = dict(b)
                nb[np0.var] = n
                partial.append((nb, n))

            for step_idx, rp in enumerate(rel_pats):
                target_pat = node_pats[step_idx + 1]
                advanced: list[tuple[dict[str, Any], GraphNode]] = []
                for pb, cur_node in partial:
                    cand_edges: list[tuple[GraphEdge, str]] = []
                    if rp.direction in ("out", "both"):
                        for e in graph.out_edges(cur_node.node_id):
                            cand_edges.append((e, e.dst))
                    if rp.direction in ("in", "both"):
                        for e in graph.in_edges(cur_node.node_id):
                            cand_edges.append((e, e.src))

                    for e, next_id in cand_edges:
                        if rp.rel_type and e.rel_type != rp.rel_type:
                            continue
                        if not _matches_inline(e.properties, rp.inline_props):
                            continue
                        next_node = graph.node_by_id(next_id)
                        if next_node is None:
                            continue
                        if target_pat.label and next_node.label != target_pat.label:
                            continue
                        if not _matches_inline(next_node.properties, target_pat.inline_props):
                            continue
                        if target_pat.var in pb and pb[target_pat.var].node_id != next_node.node_id:
                            continue
                        nb = dict(pb)
                        if rp.var:
                            nb[rp.var] = e
                        nb[target_pat.var] = next_node
                        advanced.append((nb, next_node))
                partial = advanced

            for pb, _ in partial:
                next_bindings.append(pb)
        bindings = next_bindings

    if "WHERE" in clauses:
        bindings = [
            b for b in bindings if _eval_predicate(clauses["WHERE"], b, bound_params)
        ]

    # Parse RETURN
    ret_body = clauses["RETURN"].strip()
    distinct = False
    if re.match(r"^DISTINCT\b", ret_body, re.IGNORECASE):
        distinct = True
        ret_body = ret_body[len("DISTINCT") :].strip()

    ret_items = _split_top_level(ret_body, ",")
    parsed_ret: list[tuple[str, str]] = []
    is_count_only = False
    for item in ret_items:
        m_as = re.match(r"^(.+?)\s+AS\s+`?([A-Za-z_][A-Za-z0-9_]*)`?$", item, re.IGNORECASE)
        if m_as:
            expr_s, alias_s = m_as.group(1).strip(), m_as.group(2).strip()
        else:
            expr_s, alias_s = item.strip(), item.strip()
        if re.match(r"^count\s*\(", expr_s, re.IGNORECASE):
            is_count_only = True
        parsed_ret.append((expr_s, alias_s))

    rows: list[dict[str, Any]] = []
    if is_count_only and len(parsed_ret) == 1:
        expr_s, alias_s = parsed_ret[0]
        m_cnt = re.match(r"^count\s*\(\s*(DISTINCT\s+)?(.+?)\s*\)$", expr_s, re.IGNORECASE)
        if not m_cnt:
            raise CypherParseError(f"unsupported count expression: {expr_s!r}")
        if m_cnt.group(2).strip() == "*":
            cnt = len(bindings)
        else:
            vals = [_resolve_expr(m_cnt.group(2), b, bound_params) for b in bindings]
            vals = [v for v in vals if v is not None]
            if m_cnt.group(1):
                vals = list({json.dumps(v, sort_keys=True, default=str) for v in vals})
            cnt = len(vals)
        rows = [{alias_s: cnt}]
    else:
        seen: set[str] = set()
        for b in bindings:
            row = {alias_s: _resolve_expr(expr_s, b, bound_params) for expr_s, alias_s in parsed_ret}
            if distinct:
                key = json.dumps(row, sort_keys=True, default=str)
                if key in seen:
                    continue
                seen.add(key)
            rows.append(row)

    if "ORDER BY" in clauses:
        order_specs = _split_top_level(clauses["ORDER BY"], ",")
        for spec in reversed(order_specs):
            m_ord = re.match(r"^(.+?)(?:\s+(ASC|DESC))?$", spec, re.IGNORECASE)
            if not m_ord:
                continue
            col = m_ord.group(1).strip()
            desc = (m_ord.group(2) or "ASC").upper() == "DESC"
            rows.sort(
                key=lambda r: (r.get(col) is None, str(r.get(col, ""))),
                reverse=desc,
            )

    if "LIMIT" in clauses:
        lim_val = _parse_literal(clauses["LIMIT"], bound_params)
        if not isinstance(lim_val, int) or lim_val < 0:
            raise CypherParseError(f"invalid LIMIT: {clauses['LIMIT']!r}")
        rows = rows[:lim_val]

    return rows
