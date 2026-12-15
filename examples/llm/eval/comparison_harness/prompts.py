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
