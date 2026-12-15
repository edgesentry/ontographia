from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from .models import DomainBundle, RecordingHashMismatchError

# ---------------------------------------------------------------------------
# Recording persistence & hash verification
# ---------------------------------------------------------------------------

def default_recording_path(
    recordings_dir: Path,
    domain: str,
    arm: str,
    *,
    kind: str = "fixture",
) -> Path:
    return recordings_dir / f"{domain}.{arm}.{kind}.json"


def load_and_verify_recording(
    path: Path,
    bundle: DomainBundle,
    *,
    expected_arm: str,
) -> dict[str, Any]:
    """Load a recording file and strictly verify its question-set hash and metadata."""
    if not path.is_file():
        raise FileNotFoundError(f"recording file not found: {path}")
    doc = json.loads(path.read_text(encoding="utf-8"))

    for req_key in ("model_id", "settings", "recorded_date", "question_set_hash", "arm", "domain", "outputs"):
        if req_key not in doc:
            raise ValueError(f"recording {path} missing required field: {req_key!r}")

    if doc["arm"] != expected_arm:
        raise ValueError(f"recording {path} has arm={doc['arm']!r}, expected {expected_arm!r}")
    if doc["domain"] != bundle.domain:
        raise ValueError(f"recording {path} has domain={doc['domain']!r}, expected {bundle.domain!r}")

    recorded_hash = str(doc["question_set_hash"])
    if recorded_hash != bundle.question_set_hash:
        raise RecordingHashMismatchError(
            f"question_set_hash mismatch in {path}: "
            f"recording has {recorded_hash}, current question set has {bundle.question_set_hash}"
        )

    outputs = doc["outputs"]
    missing = [q.id for q in bundle.questions if q.id not in outputs]
    if missing:
        raise ValueError(f"recording {path} missing outputs for questions: {missing}")

    return doc
