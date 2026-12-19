from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from typing import Any

from examples.llm.eval.relate_executor import RelateGraphSource


class RecordingHashMismatchError(ValueError):
    """Raised when a recording's question_set_hash does not match the question set."""


class FairnessMismatchError(ValueError):
    """Raised when fairness settings (model, settings, or schema_text_sha256) differ between arms."""


@dataclass(frozen=True)
class EvalQuestion:
    id: str
    question: str
    intent: dict[str, Any] | None = None
    expected_rejection: bool = False
    category: str = ""


@dataclass(frozen=True)
class DomainBundle:
    domain: str
    ontology_path: Path
    engine: Any
    ontology: dict[str, Any]
    intent_json_schema: dict[str, Any]
    schema_text: str
    schema_text_sha256: str
    questions: tuple[EvalQuestion, ...]
    question_set_hash: str
    graph: RelateGraphSource
    snapshot_metadata: dict[str, Any] | None = None
