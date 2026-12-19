from __future__ import annotations

import json
import re
from typing import Any, Mapping

from .constants import DIRECT_CYPHER_SYSTEM_PROMPT, INTENT_FIRST_SYSTEM_PROMPT

# ---------------------------------------------------------------------------
# Prompt builders (shared schema text) & Cypher extraction
# ---------------------------------------------------------------------------

def build_intent_first_messages(
    question: str,
    schema_text: str,
    intent_json_schema: Mapping[str, Any],
) -> list[dict[str, str]]:
    user_msg = (
        f"Question:\n{question}\n\n"
        f"Schema:\n{schema_text}\n\n"
        f"Intent JSON Schema:\n{json.dumps(intent_json_schema, indent=2)}"
    )
    return [
        {"role": "system", "content": INTENT_FIRST_SYSTEM_PROMPT},
        {"role": "user", "content": user_msg},
    ]


def build_direct_cypher_messages(
    question: str,
    schema_text: str,
) -> list[dict[str, str]]:
    user_msg = (
        f"Question:\n{question}\n\n"
        f"Schema:\n{schema_text}\n\n"
        "Return ONLY the Cypher query."
    )
    return [
        {"role": "system", "content": DIRECT_CYPHER_SYSTEM_PROMPT},
        {"role": "user", "content": user_msg},
    ]


def extract_cypher_text(raw: str) -> str:
    text = raw.strip()
    if text.startswith("```"):
        text = re.sub(r"^```(?:cypher)?\s*", "", text, flags=re.IGNORECASE)
        text = re.sub(r"\s*```$", "", text)
    return text.strip()


def _is_empty_output(value: Any) -> bool:
    if value is None:
        return True
    if isinstance(value, str) and not value.strip():
        return True
    return False


def is_intent_explicit_refusal(value: Any) -> bool:
    """True iff an Intent-first output is an explicit refusal object {"refusal": "<reason>"}."""
    return (
        isinstance(value, dict)
        and isinstance(value.get("refusal"), str)
        and bool(value["refusal"].strip())
    )


def is_cypher_explicit_refusal(value: Any) -> bool:
    """True iff a direct Text2Cypher output starts with the explicit ``REFUSAL:`` prefix."""
    if not isinstance(value, str):
        return False
    text = extract_cypher_text(value)
    if not text.startswith("REFUSAL:"):
        return False
    return bool(text[len("REFUSAL:"):].strip())


def intent_first_response_schema(intent_json_schema: Mapping[str, Any]) -> dict[str, Any]:
    """Allow the explicit refusal object alongside a schema-valid Intent in structured output.

    The Intent JSON Schema itself (also shown in the user message) is left unchanged; only the
    decoder constraint is widened so ``{"refusal": "<reason>"}`` can be emitted.
    """
    base = dict(intent_json_schema)
    defs = base.pop("$defs", None)
    base.pop("$schema", None)
    refusal = {
        "type": "object",
        "properties": {"refusal": {"type": "string"}},
        "required": ["refusal"],
        "additionalProperties": False,
    }
    out: dict[str, Any] = {"anyOf": [base, refusal]}
    if defs is not None:
        out["$defs"] = defs
    return out
