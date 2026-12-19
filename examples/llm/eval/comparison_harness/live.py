from __future__ import annotations

import json
import re
from datetime import datetime, timezone
from typing import Any

from .models import DomainBundle
from .prompts import (
    build_direct_cypher_messages,
    build_intent_first_messages,
    extract_cypher_text,
    intent_first_response_schema,
)

# ---------------------------------------------------------------------------
# Live-mode client (opt-in only; never imported or called on default offline path)
# ---------------------------------------------------------------------------

def _create_openai_client(
    *,
    base_url: str,
    api_key: str,
    timeout_s: float = 120.0,
) -> Any:
    """Create an OpenAI-compatible client (used by LiteLLM/OpenAI live mode only)."""
    from openai import OpenAI  # noqa: PLC0415 - intentionally lazy so offline never imports openai

    return OpenAI(
        api_key=api_key,
        base_url=base_url.rstrip("/"),
        timeout=timeout_s,
    )


def run_live_arm(
    bundle: DomainBundle,
    *,
    arm: str,
    model_id: str,
    temperature: float,
    base_url: str,
    api_key: str,
    recorded_date: str | None = None,
) -> dict[str, Any]:
    """Execute one arm live via OpenAI-compatible / LiteLLM wiring and build a recording.

    Per-item API or decode errors are recorded on that item rather than aborting
    the run, so partial results are always preserved and written to JSON.
    """
    from examples.llm.eval import comparison_harness as _ch

    client = _ch._create_openai_client(base_url=base_url, api_key=api_key)
    outputs: dict[str, Any] = {}

    for q in bundle.questions:
        if arm == "intent_first":
            messages = build_intent_first_messages(
                q.question, bundle.schema_text, bundle.intent_json_schema
            )
            kwargs: dict[str, Any] = {
                "model": model_id,
                "messages": messages,
                "temperature": temperature,
                "response_format": {
                    "type": "json_schema",
                    "json_schema": {
                        "name": "ontographia_intent",
                        "schema": intent_first_response_schema(bundle.intent_json_schema),
                        "strict": True,
                    },
                },
            }
            try:
                try:
                    resp = client.chat.completions.create(**kwargs)
                except Exception:  # noqa: BLE001 - fallback to json_object like OpenAICompatibleBackend
                    kwargs["response_format"] = {"type": "json_object"}
                    resp = client.chat.completions.create(**kwargs)
                content = resp.choices[0].message.content or ""
                cleaned = re.sub(r"^```(?:json)?\s*|\s*```$", "", content.strip())
                if not cleaned:
                    parsed: Any = ""
                else:
                    try:
                        parsed = json.loads(cleaned)
                    except json.JSONDecodeError:
                        parsed = content
                outputs[q.id] = {"intent": parsed}
            except Exception as exc:  # noqa: BLE001
                outputs[q.id] = {"intent": None, "live_error": str(exc)}
        elif arm == "direct_text2cypher":
            messages = build_direct_cypher_messages(q.question, bundle.schema_text)
            try:
                resp = client.chat.completions.create(
                    model=model_id,
                    messages=messages,
                    temperature=temperature,
                )
                content = resp.choices[0].message.content or ""
                outputs[q.id] = {"cypher": extract_cypher_text(content), "params": {}}
            except Exception as exc:  # noqa: BLE001
                outputs[q.id] = {"cypher": None, "params": {}, "live_error": str(exc)}
        else:
            raise ValueError(f"unknown arm: {arm!r}")

    return {
        "schema_version": "1.0",
        "recording_kind": "live",
        "domain": bundle.domain,
        "arm": arm,
        "model_id": model_id,
        "settings": {"temperature": temperature},
        "recorded_date": recorded_date or datetime.now(timezone.utc).strftime("%Y-%m-%d"),
        "question_set_hash": bundle.question_set_hash,
        "schema_text_sha256": bundle.schema_text_sha256,
        "outputs": outputs,
    }
