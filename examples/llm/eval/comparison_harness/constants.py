from __future__ import annotations

from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
FIXTURES_DIR = ROOT / "examples" / "llm" / "eval" / "fixtures"
COMPARISON_FIXTURES_DIR = FIXTURES_DIR / "comparison"
RECORDINGS_DIR = COMPARISON_FIXTURES_DIR / "recordings"
PRIORA_ONTOLOGY_PATH = FIXTURES_DIR / "priora" / "lineage.linkml.yaml"
PRIORA_SNAPSHOT_DIR = FIXTURES_DIR / "priora" / "snapshot" / "so101-20261213-49125718560-1"
PRIORA_LARGE_ONTOLOGY_PATH = FIXTURES_DIR / "priora" / "lineage_large.linkml.yaml"
PRIORA_LARGE_SNAPSHOT_DIR = FIXTURES_DIR / "priora" / "snapshot" / "large-20261218"
MANUFACTURING_ONTOLOGY_PATH = ROOT / "examples" / "manufacturing.linkml.yaml"
MANUFACTURING_GRAPH_PATH = COMPARISON_FIXTURES_DIR / "manufacturing_graph.json"
LEROBOT_QUESTIONS_PATH = COMPARISON_FIXTURES_DIR / "lerobot_mujoco_questions.json"
LEROBOT_GOLDENS_PATH = COMPARISON_FIXTURES_DIR / "lerobot_mujoco_goldens.json"
LEROBOT_LARGE_QUESTIONS_PATH = COMPARISON_FIXTURES_DIR / "lerobot_mujoco_large_questions.json"
LEROBOT_LARGE_HARD_QUESTIONS_PATH = COMPARISON_FIXTURES_DIR / "lerobot_mujoco_large_hard_questions.json"
LEROBOT_LARGE_GOLDENS_PATH = COMPARISON_FIXTURES_DIR / "lerobot_mujoco_large_goldens.json"
LEROBOT_LARGE_GOLD_CHECKS_PATH = COMPARISON_FIXTURES_DIR / "lerobot_mujoco_large_gold_checks.json"
TRACK_A_SPLIT_PATH = ROOT / "examples" / "llm" / "eval" / "splits" / "track_a_v1.json"

CAVEAT_TEXT = (
    "This comparison is not an apples-to-apples academic Text2Cypher leaderboard. "
    "It evaluates Ontographia's constrained Intent-first path against a direct "
    "Text2Cypher baseline on pinned domain graphs under matched prompt schema and "
    "model settings using embedded Relate. Rows marked FIXTURE replay committed "
    "synthetic recordings for offline harness verification and are not live model "
    "measurements; only rows marked live come from model API runs."
)

UNSUPPORTED_DENOMINATOR_RULE = (
    "Items rejected by Relate as unsupported_by_engine are reported separately in "
    "the Unsupported column, excluded from Exec/Soft match and Soft F1 denominators, "
    "and never counted as model errors."
)

EXPLICIT_REFUSAL_RULES = (
    "- Map the question's wording onto the schema by meaning, not by literal spelling. "
    "Natural-language references to an entity's name or identifier (for example \"named X\", "
    "\"called X\", \"with name X\", \"titled X\") refer to that entity's declared identifier or "
    "display-name property in the schema (such as `id` or `label`), even if no property is "
    "literally named `name`. Do not refuse because a word in the question is not spelled like "
    "a schema element when it has a semantic equivalent.\n"
    "- Refuse explicitly ONLY in these two cases: (a) the question asks to create, update, delete, "
    "or otherwise modify data, or (b) the question asks for a node class, relationship type, or "
    "property that has NO semantic equivalent anywhere in the provided schema. In those cases, "
    "do NOT silently substitute an unrelated class, relationship, or property, and do NOT rewrite "
    "a write request into a read query.\n"
    "- Whether a named entity value actually exists in the data is not a reason to refuse; answer "
    "the read query using the identifier or display-name property.\n"
)

DIRECT_CYPHER_SYSTEM_PROMPT = """\
You translate natural-language graph questions into read-only Cypher queries.

Rules:
- Output ONLY a single read-only Cypher query (no prose, no explanations).
- Use ONLY the node labels, relationship types, and property names listed in the schema.
- Do NOT emit write clauses (CREATE, MERGE, DELETE, SET, REMOVE, DROP).
- When returning entities, return their declared scalar identifier property (never whole nodes).
- Return ONLY the columns explicitly requested by the question; do not add unrequested extra columns.
- Do NOT add a default LIMIT unless the question explicitly asks for a limited or top-N number of results.
""" + EXPLICIT_REFUSAL_RULES + """\
- To refuse, output ONLY one line: REFUSAL: <short reason>
"""

INTENT_FIRST_SYSTEM_PROMPT = """\
You translate natural-language graph questions into Ontographia Intent JSON.

Rules:
- Output ONLY valid JSON matching the provided JSON Schema, unless refusing as described below.
- Never output Cypher, SQL, GQL, or any query language.
- Use ONLY the node classes, relationship names, and property names listed in the schema.
- When returning entities, return their declared scalar identifier property (never whole nodes).
- Return ONLY the columns explicitly requested by the question; do not add unrequested extra columns.
- Do NOT add a default "limit" unless the question explicitly asks for a limited or top-N number of results.
""" + EXPLICIT_REFUSAL_RULES + """\
- To refuse, output ONLY this JSON object: {"refusal": "<short reason>"}
"""
