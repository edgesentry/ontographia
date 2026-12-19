"""One-command offline comparison: Intent-first vs direct Text2Cypher (issue #226).

Replays committed per-question recordings for both arms on the LeRobot/MuJoCo
(priora lineage) and manufacturing domains, scores them offline against
in-memory graphs, prints one Markdown comparison table, and writes a
deterministic JSON report.

Use ``--live`` only when you intentionally want to call an OpenAI-compatible /
LiteLLM endpoint for both arms with identical settings.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from examples.llm.eval.comparison_harness import (  # noqa: E402
    FairnessMismatchError,
    RECORDINGS_DIR,
    RecordingHashMismatchError,
    render_markdown_table,
    run_comparison,
)

DEFAULT_JSON_OUT = ROOT / "examples" / "llm" / "eval" / "out" / "comparison.json"


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="run_comparison.py",
        description=(
            "Compare Intent-first (Ontographia Engine.build) vs direct Text2Cypher "
            "on the LeRobot/MuJoCo (priora) and manufacturing domains. "
            "Runs 100% offline by default from committed recordings with no network, "
            "no API key, and no Neo4j."
        ),
        epilog=(
            "Examples:\n"
            "  uv run python examples/llm/eval/run_comparison.py\n"
            "  uv run python examples/llm/eval/run_comparison.py --json-out /tmp/cmp.json\n"
            "  uv run python examples/llm/eval/run_comparison.py --domains lerobot_mujoco\n"
            "  uv run python examples/llm/eval/run_comparison.py --live --model gpt-4o-mini --record\n"
        ),
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "--domains",
        default="lerobot_mujoco,lerobot_mujoco_large,manufacturing",
        help=(
            "Comma-separated domains to evaluate "
            "(default: lerobot_mujoco,lerobot_mujoco_large,manufacturing)."
        ),
    )
    parser.add_argument(
        "--recordings-dir",
        type=Path,
        default=RECORDINGS_DIR,
        help=f"Directory containing per-domain/arm recordings (default: {RECORDINGS_DIR}).",
    )
    parser.add_argument(
        "--recording-kind",
        choices=("fixture", "live"),
        default="fixture",
        help="Recording kind to replay in offline mode (default: fixture).",
    )
    parser.add_argument(
        "--json-out",
        type=Path,
        default=DEFAULT_JSON_OUT,
        help=f"Path to write per-question + summary JSON report (default: {DEFAULT_JSON_OUT}).",
    )
    parser.add_argument(
        "--live",
        action="store_true",
        help="Opt-in live mode: call OpenAI-compatible / LiteLLM endpoint for both arms (default: off).",
    )
    parser.add_argument(
        "--record",
        action="store_true",
        help="Opt-in: write live recordings to --recordings-dir (requires --live; never touches baselines).",
    )
    parser.add_argument(
        "--model",
        default=None,
        help="Model ID / LiteLLM alias for --live mode (default: $OPENAI_MODEL or gpt-4o-mini).",
    )
    parser.add_argument(
        "--temperature",
        type=float,
        default=0.0,
        help="Sampling temperature for both arms in --live mode (default: 0.0).",
    )
    parser.add_argument(
        "--base-url",
        default=None,
        help="OpenAI-compatible base URL for --live mode (default: $OPENAI_BASE_URL or http://127.0.0.1:4000/v1).",
    )
    parser.add_argument(
        "--api-key",
        default=None,
        help="API key for --live mode (default: $OPENAI_API_KEY).",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    if args.record and not args.live:
        print("error: --record requires --live (refusing to overwrite recordings in offline replay)", file=sys.stderr)
        return 2

    domains = [d.strip() for d in args.domains.split(",") if d.strip()]
    if not domains:
        print("error: --domains must specify at least one domain", file=sys.stderr)
        return 2

    try:
        result = run_comparison(
            domains=domains,
            recordings_dir=args.recordings_dir,
            recording_kind=args.recording_kind,
            live=args.live,
            record=args.record,
            model_id=args.model,
            temperature=args.temperature,
            base_url=args.base_url,
            api_key=args.api_key,
        )
    except (RecordingHashMismatchError, FairnessMismatchError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    except (FileNotFoundError, ValueError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    args.json_out.parent.mkdir(parents=True, exist_ok=True)
    args.json_out.write_text(
        json.dumps(result, indent=2, sort_keys=True, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    print(render_markdown_table(result))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
