from __future__ import annotations

import hashlib
import json
from typing import Any, Mapping, Sequence

from .models import EvalQuestion

# ---------------------------------------------------------------------------
# Canonical schema text & hashing
# ---------------------------------------------------------------------------

def format_schema_text(ontology: Mapping[str, Any]) -> str:
    """Render deterministic ontology schema text shared identically by both arms."""
    classes = sorted(
        (str(c["name"]), str(c.get("description") or "").strip())
        for c in (ontology.get("classes") or [])
        if c.get("name")
    )
    rels = sorted(
        (
            str(r["name"]),
            str(r.get("from_class") or ""),
            str(r.get("to_class") or ""),
            sorted(
                str(p["name"])
                for p in (r.get("properties") or [])
                if p.get("name")
            ),
        )
        for r in (ontology.get("relationships") or [])
        if r.get("name")
    )
    props_by_class: dict[str, dict[str, tuple[bool, str]]] = {}
    for prop in ontology.get("properties") or []:
        owner = prop.get("owner_class")
        name = prop.get("name")
        if owner and name:
            class_props = props_by_class.setdefault(str(owner), {})
            pname = str(name)
            prev_id, prev_dt = class_props.get(pname, (False, ""))
            is_id = prev_id or bool(prop.get("identifier"))
            dtype = str(prev_dt or prop.get("datatype") or "").strip()
            class_props[pname] = (is_id, dtype)

    lines: list[str] = ["Classes:"]
    for cname, desc in classes:
        id_props = sorted(
            pname for pname, (is_id, _) in props_by_class.get(cname, {}).items() if is_id
        )
        id_tag = f" [identifier: {', '.join(id_props)}]" if id_props else ""
        if desc:
            lines.append(f"  - {cname}{id_tag}: {desc}")
        else:
            lines.append(f"  - {cname}{id_tag}")

    lines.append("Relationships:")
    for rname, src, dst, rprops in rels:
        suffix = f" (properties: {', '.join(rprops)})" if rprops else ""
        lines.append(f"  - ({src})-[:{rname}]->({dst}){suffix}")

    lines.append("Properties per class:")
    for cname in sorted(props_by_class):
        ordered_props = sorted(
            props_by_class[cname],
            key=lambda pname: (not props_by_class[cname][pname][0], pname),
        )
        formatted = []
        for pname in ordered_props:
            is_id, dtype = props_by_class[cname][pname]
            if is_id and dtype:
                formatted.append(f"{pname} (identifier): {dtype}")
            elif is_id:
                formatted.append(f"{pname} (identifier)")
            elif dtype:
                formatted.append(f"{pname}: {dtype}")
            else:
                formatted.append(pname)
        lines.append(f"  - {cname}: {', '.join(formatted)}")

    return "\n".join(lines)


def sha256_text(text: str) -> str:
    return "sha256:" + hashlib.sha256(text.encode("utf-8")).hexdigest()


def compute_question_set_hash(questions: Sequence[EvalQuestion]) -> str:
    payload: list[dict[str, Any]] = []
    for q in questions:
        item: dict[str, Any] = {"id": q.id, "question": q.question, "intent": q.intent}
        if q.expected_rejection:
            item["expected_rejection"] = True
        payload.append(item)
    canonical = json.dumps(payload, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return sha256_text(canonical)
