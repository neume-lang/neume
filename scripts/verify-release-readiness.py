#!/usr/bin/env python3
"""Bind clean-host reports and fail closed on Neume release readiness."""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import re
import sys
from pathlib import Path, PurePosixPath
from typing import Any


SCHEMA_VERSION = 1
MAX_JSON_BYTES = 1024 * 1024
MAX_CHECKSUM_BYTES = 4 * 1024 * 1024
MAX_EVIDENCE_BYTES = 4 * 1024 * 1024
MAX_ARTIFACTS_PER_REPORT = 256
MAX_CHECKSUM_ENTRIES = 4096
MAX_TEXT = 512

EXPECTED_TARGETS = frozenset(
    {
        "x86_64-unknown-linux-gnu",
        "x86_64-apple-darwin",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    }
)
EXPECTED_ITEMS = frozenset({"REL-007", "OPS-001", "GOV-001", "ACC-001"})
PRERELEASE_ADVISORY_ITEMS = frozenset({"OPS-001", "GOV-001", "ACC-001"})
APPROVAL_ENVIRONMENT = "release-acceptance"
REQUIRED_REHEARSAL_CHECKS = frozenset(
    {
        "native_archive",
        "wheel",
        "vsix",
        "first_sound",
        "tui",
        "offline_render",
        "wasm_extension_activation",
        "audio_profile",
    }
)
REQUIRED_LINUX_REHEARSAL_CHECKS = frozenset(
    {"rust_crates", "documentation", "checksums", "csound_open_engine"}
)
HEX_40 = re.compile(r"^[0-9a-f]{40}$")
HEX_64 = re.compile(r"^[0-9a-f]{64}$")
VERSION = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?$")
PLACEHOLDER = re.compile(
    r"(?i)(?:\bplaceholder\b|\bnot[ _-]?run\b|\bnot[ _-]?ready\b|\bblocked\b|\btodo\b|\btbd\b|\bdummy\b|\bexample\b|\breplace[ _-]?me\b|<[^>]+>)"
)


class ReadinessError(RuntimeError):
    """Release evidence failed a bounded readiness invariant."""


def duplicate_safe_object(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    result: dict[str, Any] = {}
    for key, value in pairs:
        if key in result:
            raise ReadinessError(f"duplicate JSON key: {key}")
        result[key] = value
    return result


def read_json(path: Path, *, maximum: int = MAX_JSON_BYTES) -> dict[str, Any]:
    try:
        if path.is_symlink() or not path.is_file():
            raise ReadinessError(f"JSON input must be a regular non-symlink file: {path}")
        size = path.stat().st_size
        if size > maximum:
            raise ReadinessError(f"JSON input exceeds {maximum} bytes: {path}")
        value = json.loads(
            path.read_text(encoding="utf-8"), object_pairs_hook=duplicate_safe_object
        )
    except ReadinessError:
        raise
    except (OSError, UnicodeError, json.JSONDecodeError) as error:
        raise ReadinessError(f"cannot read JSON {path}: {error}") from error
    if not isinstance(value, dict):
        raise ReadinessError(f"JSON root must be an object: {path}")
    return value


def write_json(path: Path, value: dict[str, Any]) -> None:
    if path.exists():
        raise ReadinessError(f"refusing to overwrite output: {path}")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def canonical_json_sha256(value: dict[str, Any]) -> str:
    payload = (json.dumps(value, indent=2, sort_keys=True) + "\n").encode("utf-8")
    return hashlib.sha256(payload).hexdigest()


def exact_object(
    value: Any, required: set[str], field: str
) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise ReadinessError(f"{field} must be an object")
    keys = set(value)
    if keys != required:
        missing = sorted(required - keys)
        unknown = sorted(keys - required)
        details = []
        if missing:
            details.append("missing " + ", ".join(missing))
        if unknown:
            details.append("unknown " + ", ".join(unknown))
        raise ReadinessError(f"{field} has invalid keys: {'; '.join(details)}")
    return value


def bounded_text(value: Any, field: str, *, maximum: int = MAX_TEXT) -> str:
    if not isinstance(value, str) or not value.strip() or len(value) > maximum:
        raise ReadinessError(f"{field} must contain 1 to {maximum} characters")
    return value


def exact_version(value: Any, field: str) -> str:
    text = bounded_text(value, field, maximum=128)
    if VERSION.fullmatch(text) is None:
        raise ReadinessError(f"{field} must be a normalized release version")
    return text


def exact_commit(value: Any, field: str) -> str:
    if not isinstance(value, str) or HEX_40.fullmatch(value) is None:
        raise ReadinessError(f"{field} must be a lowercase 40-digit Git commit")
    return value


def exact_digest(value: Any, field: str) -> str:
    if not isinstance(value, str) or HEX_64.fullmatch(value) is None:
        raise ReadinessError(f"{field} must be a lowercase SHA-256 digest")
    return value


def timestamp(value: Any, field: str) -> str:
    text = bounded_text(value, field, maximum=64)
    try:
        parsed = dt.datetime.fromisoformat(text.replace("Z", "+00:00"))
    except ValueError as error:
        raise ReadinessError(f"{field} must be an RFC 3339 timestamp") from error
    if parsed.tzinfo is None:
        raise ReadinessError(f"{field} must include a UTC offset")
    return text


def reject_placeholder(value: str, field: str) -> None:
    if PLACEHOLDER.search(value):
        raise ReadinessError(f"{field} contains a placeholder or non-ready state")


def safe_relative_path(value: Any, field: str) -> PurePosixPath:
    text = bounded_text(value, field, maximum=256)
    if "\\" in text:
        raise ReadinessError(f"{field} must use POSIX separators")
    path = PurePosixPath(text)
    if path.is_absolute() or ".." in path.parts or "." in path.parts:
        raise ReadinessError(f"{field} must remain within the readiness directory")
    return path


def parse_checksums(path: Path) -> tuple[dict[str, str], str]:
    if path.is_symlink() or not path.is_file():
        raise ReadinessError("SHA256SUMS must be a regular non-symlink file")
    if path.stat().st_size > MAX_CHECKSUM_BYTES:
        raise ReadinessError("SHA256SUMS exceeds the bounded input limit")
    try:
        lines = path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeError) as error:
        raise ReadinessError(f"cannot read SHA256SUMS: {error}") from error
    if not lines or len(lines) > MAX_CHECKSUM_ENTRIES:
        raise ReadinessError("SHA256SUMS has an invalid entry count")
    entries: dict[str, str] = {}
    for index, line in enumerate(lines, start=1):
        match = re.fullmatch(r"([0-9a-f]{64}) [ *]([^/\\\x00]+)", line)
        if match is None:
            raise ReadinessError(f"SHA256SUMS line {index} is malformed")
        digest, filename = match.groups()
        if filename in entries:
            raise ReadinessError(f"SHA256SUMS repeats {filename}")
        entries[filename] = digest
    return entries, sha256(path)


def validate_source_report(
    report: dict[str, Any],
    *,
    expected_version: str,
    expected_target: str,
    checksums: dict[str, str],
    require_complete: bool,
) -> None:
    report = exact_object(
        report,
        {
            "schema_version",
            "version",
            "target",
            "status",
            "release_signoff",
            "artifacts",
            "checks",
            "blocked",
        },
        "rehearsal report",
    )
    if report["schema_version"] != 1:
        raise ReadinessError("rehearsal report schema_version must be 1")
    if report["version"] != expected_version:
        raise ReadinessError("rehearsal report version does not match the candidate")
    if report["target"] != expected_target:
        raise ReadinessError("rehearsal report target does not match its binding")
    if expected_target not in EXPECTED_TARGETS:
        raise ReadinessError(f"unknown clean-host target: {expected_target}")
    bounded_text(report["status"], "rehearsal report status", maximum=64)
    if report["status"] != "repository_ready_checks_passed" or report["release_signoff"] is not False:
        raise ReadinessError("clean-host report must describe completed unsigned observations")
    if report["blocked"] != []:
        raise ReadinessError("clean-host report has blockers within the native release scope")

    artifacts = report["artifacts"]
    if not isinstance(artifacts, list) or not artifacts or len(artifacts) > MAX_ARTIFACTS_PER_REPORT:
        raise ReadinessError("clean-host report artifacts have an invalid count")
    seen: set[str] = set()
    for index, artifact in enumerate(artifacts):
        artifact = exact_object(artifact, {"name", "sha256"}, f"artifacts[{index}]")
        name = bounded_text(artifact["name"], f"artifacts[{index}].name", maximum=256)
        if "/" in name or "\\" in name or name in seen:
            raise ReadinessError(f"artifacts[{index}].name is unsafe or repeated")
        seen.add(name)
        digest = exact_digest(artifact["sha256"], f"artifacts[{index}].sha256")
        if checksums.get(name) != digest:
            raise ReadinessError(f"artifact {name} does not match SHA256SUMS")
    checks = report["checks"]
    if not isinstance(checks, list) or not checks or len(checks) > 64:
        raise ReadinessError("clean-host report checks have an invalid count")
    normalized_checks = [bounded_text(item, "clean-host check", maximum=128) for item in checks]
    if len(set(normalized_checks)) != len(normalized_checks):
        raise ReadinessError("clean-host report checks must be unique")
    if require_complete:
        required_checks = set(REQUIRED_REHEARSAL_CHECKS)
        if expected_target == "x86_64-unknown-linux-gnu":
            required_checks.update(REQUIRED_LINUX_REHEARSAL_CHECKS)
        missing_checks = sorted(required_checks - set(normalized_checks))
        if missing_checks:
            raise ReadinessError(
                "clean-host report is missing required checks: " + ", ".join(missing_checks)
            )


def bind_rehearsal(
    source_report: Path,
    output: Path,
    *,
    version: str,
    commit: str,
    checksums_path: Path,
    target: str,
) -> dict[str, Any]:
    version = exact_version(version, "candidate version")
    commit = exact_commit(commit, "candidate commit")
    checksums, checksum_digest = parse_checksums(checksums_path)
    report = read_json(source_report)
    validate_source_report(
        report,
        expected_version=version,
        expected_target=target,
        checksums=checksums,
        require_complete=False,
    )
    bound = {
        "schema_version": SCHEMA_VERSION,
        "kind": "neume_clean_host_rehearsal",
        "candidate": {
            "version": version,
            "commit": commit,
            "checksum_manifest_sha256": checksum_digest,
        },
        "target": target,
        "source_report_sha256": canonical_json_sha256(report),
        "report": report,
    }
    write_json(output, bound)
    return bound


def validate_bound_report(
    value: dict[str, Any],
    *,
    expected_version: str,
    expected_commit: str,
    checksum_digest: str,
    checksums: dict[str, str],
) -> str:
    value = exact_object(
        value,
        {"schema_version", "kind", "candidate", "target", "source_report_sha256", "report"},
        "bound rehearsal report",
    )
    if value["schema_version"] != SCHEMA_VERSION or value["kind"] != "neume_clean_host_rehearsal":
        raise ReadinessError("bound rehearsal report has unknown schema or kind")
    candidate = exact_object(
        value["candidate"],
        {"version", "commit", "checksum_manifest_sha256"},
        "bound rehearsal candidate",
    )
    if candidate["version"] != expected_version:
        raise ReadinessError("bound rehearsal version does not match the candidate")
    if candidate["commit"] != expected_commit:
        raise ReadinessError("bound rehearsal commit does not match the candidate")
    if candidate["checksum_manifest_sha256"] != checksum_digest:
        raise ReadinessError("bound rehearsal checksum identity does not match SHA256SUMS")
    exact_digest(value["source_report_sha256"], "source_report_sha256")
    target = bounded_text(value["target"], "bound rehearsal target", maximum=64)
    validate_source_report(
        value["report"],
        expected_version=expected_version,
        expected_target=target,
        checksums=checksums,
        require_complete=True,
    )
    if canonical_json_sha256(value["report"]) != value["source_report_sha256"]:
        raise ReadinessError("bound source report digest is invalid")
    return target


def validate_record(
    value: dict[str, Any],
    *,
    expected_item: str,
    expected_version: str,
    evidence_root: Path,
) -> dict[str, Any]:
    value = exact_object(
        value,
        {"schema_version", "kind", "item", "status", "candidate", "evidence", "review", "notes"},
        f"{expected_item} readiness record",
    )
    if value["schema_version"] != SCHEMA_VERSION or value["kind"] != "neume_release_readiness_evidence":
        raise ReadinessError(f"{expected_item} has unknown schema or kind")
    if value["item"] != expected_item:
        raise ReadinessError(f"readiness record item does not match {expected_item}")
    if value["status"] != "accepted":
        raise ReadinessError(f"{expected_item} status must be accepted")
    candidate = exact_object(
        value["candidate"],
        {"version"},
        f"{expected_item}.candidate",
    )
    if candidate != {"version": expected_version}:
        raise ReadinessError(f"{expected_item} is not bound to the candidate version")

    evidence = exact_object(
        value["evidence"], {"path", "sha256"}, f"{expected_item}.evidence"
    )
    relative = safe_relative_path(evidence["path"], f"{expected_item}.evidence.path")
    reject_placeholder(relative.as_posix(), f"{expected_item}.evidence.path")
    expected_digest = exact_digest(evidence["sha256"], f"{expected_item}.evidence.sha256")
    try:
        root = evidence_root.resolve(strict=True)
        path = evidence_root.joinpath(*relative.parts)
        resolved = path.resolve(strict=True)
        resolved.relative_to(root)
    except (OSError, ValueError) as error:
        raise ReadinessError(f"{expected_item} evidence is missing or escapes its root") from error
    if path.is_symlink() or not resolved.is_file():
        raise ReadinessError(f"{expected_item} evidence must be a regular non-symlink file")
    if resolved.stat().st_size > MAX_EVIDENCE_BYTES:
        raise ReadinessError(f"{expected_item} evidence exceeds the bounded input limit")
    if sha256(resolved) != expected_digest:
        raise ReadinessError(f"{expected_item} evidence digest is invalid")

    review = exact_object(
        value["review"],
        {"status", "reviewers", "reviewed_at", "decision_ref"},
        f"{expected_item}.review",
    )
    if review["status"] != "approved":
        raise ReadinessError(f"{expected_item} review status must be approved")
    reviewers = review["reviewers"]
    if not isinstance(reviewers, list) or not 1 <= len(reviewers) <= 8:
        raise ReadinessError(f"{expected_item} must have 1 to 8 reviewers")
    for index, reviewer in enumerate(reviewers):
        text = bounded_text(reviewer, f"{expected_item}.reviewers[{index}]", maximum=128)
        reject_placeholder(text, f"{expected_item}.reviewers[{index}]")
    timestamp(review["reviewed_at"], f"{expected_item}.reviewed_at")
    decision_ref = bounded_text(
        review["decision_ref"], f"{expected_item}.decision_ref", maximum=256
    )
    reject_placeholder(decision_ref, f"{expected_item}.decision_ref")
    notes = value["notes"]
    if not isinstance(notes, list) or len(notes) > 32:
        raise ReadinessError(f"{expected_item}.notes must be a bounded array")
    for index, note in enumerate(notes):
        text = bounded_text(note, f"{expected_item}.notes[{index}]")
        reject_placeholder(text, f"{expected_item}.notes[{index}]")
    return {
        "item": expected_item,
        "evidence_sha256": expected_digest,
        "reviewed_at": review["reviewed_at"],
        "decision_ref": decision_ref,
    }


def verify_readiness(
    reports_root: Path,
    records_root: Path,
    evidence_root: Path,
    checksums_path: Path,
    *,
    version: str,
    commit: str,
) -> dict[str, Any]:
    version = exact_version(version, "candidate version")
    commit = exact_commit(commit, "candidate commit")
    checksums, checksum_digest = parse_checksums(checksums_path)
    if reports_root.is_symlink() or not reports_root.is_dir():
        raise ReadinessError("reports root must be a regular directory")
    report_paths = sorted(reports_root.rglob("readiness-rehearsal-report.json"))
    if len(report_paths) != len(EXPECTED_TARGETS):
        raise ReadinessError(
            f"expected {len(EXPECTED_TARGETS)} bound clean-host reports, found {len(report_paths)}"
        )
    reports: dict[str, str] = {}
    for path in report_paths:
        target = validate_bound_report(
            read_json(path),
            expected_version=version,
            expected_commit=commit,
            checksum_digest=checksum_digest,
            checksums=checksums,
        )
        if target in reports:
            raise ReadinessError(f"duplicate clean-host target: {target}")
        reports[target] = sha256(path)
    targets = set(reports)
    if targets != EXPECTED_TARGETS:
        missing = sorted(EXPECTED_TARGETS - targets)
        unknown = sorted(targets - EXPECTED_TARGETS)
        raise ReadinessError(
            f"clean-host target set is invalid: missing {missing}, unknown {unknown}"
        )

    if records_root.is_symlink() or not records_root.is_dir():
        raise ReadinessError("records root must be a regular directory")
    record_paths = sorted(records_root.glob("*.json"))
    advisory_items = PRERELEASE_ADVISORY_ITEMS if version.startswith("0.") else frozenset()
    required_items = EXPECTED_ITEMS - advisory_items
    allowed_names = {f"{item}.json" for item in EXPECTED_ITEMS}
    required_names = {f"{item}.json" for item in required_items}
    actual_names = {path.name for path in record_paths}
    if not required_names <= actual_names <= allowed_names:
        raise ReadinessError(
            f"readiness record set is invalid: required {sorted(required_names)}, found {sorted(actual_names)}"
        )

    evidence = []
    for item in sorted(EXPECTED_ITEMS):
        record_path = records_root / f"{item}.json"
        try:
            record = validate_record(
                read_json(record_path),
                expected_item=item,
                expected_version=version,
                evidence_root=evidence_root,
            )
        except ReadinessError as error:
            if item in required_items:
                raise
            evidence.append({"item": item, "status": "advisory_pending", "reason": str(error)})
            continue

        evidence.append({**record, "status": "accepted", "record_sha256": sha256(record_path)})
    return {
        "schema_version": SCHEMA_VERSION,
        "kind": "neume_release_candidate",
        "status": "awaiting_approval",
        "candidate": {
            "version": version,
            "commit": commit,
            "checksum_manifest_sha256": checksum_digest,
        },
        "clean_host_targets": sorted(targets),
        "clean_host_reports": dict(sorted(reports.items())),
        "evidence": evidence,
    }


def authorize_candidate(
    candidate_path: Path,
    expected_digest: str,
    reviews_path: Path,
    *,
    initiator: str,
    run_id: str,
    run_attempt: str,
    sole_maintainer: str | None = None,
) -> dict[str, Any]:
    """Record a protected GitHub environment approval for one prepared candidate."""
    if not re.fullmatch(r"[1-9][0-9]{0,19}", run_id) or run_attempt != "1":
        raise ReadinessError("approval requires the first attempt of an identified workflow run")
    initiator = bounded_text(initiator, "workflow initiator", maximum=128).casefold()
    if sole_maintainer is not None:
        sole_maintainer = bounded_text(sole_maintainer, "sole maintainer", maximum=128).casefold()
    candidate = exact_object(
        read_json(candidate_path),
        {"schema_version", "kind", "status", "candidate", "clean_host_targets", "clean_host_reports", "evidence"},
        "prepared candidate",
    )
    if (candidate["schema_version"], candidate["kind"], candidate["status"]) != (
        SCHEMA_VERSION, "neume_release_candidate", "awaiting_approval"
    ):
        raise ReadinessError("expected a prepared candidate awaiting approval")
    if sha256(candidate_path) != exact_digest(expected_digest, "prepared candidate digest"):
        raise ReadinessError("prepared candidate bytes differ from the review input")

    reviews = exact_object(read_json(reviews_path), {"reviews"}, "workflow review history")["reviews"]
    if not isinstance(reviews, list) or len(reviews) > 128:
        raise ReadinessError("workflow review history must be a bounded array")
    approvers: set[str] = set()
    for review in reviews:
        review = exact_object(review, {"state", "environments", "reviewer", "reviewer_type"}, "workflow review")
        environments = review["environments"]
        if not isinstance(environments, list) or not all(isinstance(name, str) for name in environments):
            raise ReadinessError("workflow review environments must be names")
        if APPROVAL_ENVIRONMENT not in environments:
            continue
        if review["state"] == "rejected":
            raise ReadinessError("the protected release environment was rejected")
        if review["state"] == "approved" and review["reviewer_type"] == "User":
            reviewer = bounded_text(review["reviewer"], "GitHub reviewer", maximum=128)
            if reviewer.casefold() != initiator or reviewer.casefold() == sole_maintainer:
                approvers.add(reviewer)
    if not approvers:
        raise ReadinessError("the protected release environment needs recorded human approval")

    return {
        **candidate,
        "kind": "neume_release_readiness_result",
        "status": "accepted",
        "approval": {
            "environment": APPROVAL_ENVIRONMENT,
            "github_run_id": run_id,
            "prepared_candidate_sha256": expected_digest,
            "reviewers": sorted(approvers),
        },
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    bind = commands.add_parser("bind-rehearsal")
    bind.add_argument("--source-report", type=Path, required=True)
    bind.add_argument("--output", type=Path, required=True)
    bind.add_argument("--version", required=True)
    bind.add_argument("--commit", required=True)
    bind.add_argument("--checksums", type=Path, required=True)
    bind.add_argument("--target", required=True)
    verify = commands.add_parser("verify")
    verify.add_argument("--reports-root", type=Path, required=True)
    verify.add_argument("--records-root", type=Path, required=True)
    verify.add_argument("--evidence-root", type=Path, required=True)
    verify.add_argument("--checksums", type=Path, required=True)
    verify.add_argument("--version", required=True)
    verify.add_argument("--commit", required=True)
    verify.add_argument("--output", type=Path)
    authorize = commands.add_parser("authorize")
    authorize.add_argument("--candidate", type=Path, required=True)
    authorize.add_argument("--candidate-sha256", required=True)
    authorize.add_argument("--reviews", type=Path, required=True)
    authorize.add_argument("--initiator", required=True)
    authorize.add_argument("--run-id", required=True)
    authorize.add_argument("--run-attempt", required=True)
    authorize.add_argument("--sole-maintainer", help="GitHub login configured in release-acceptance")
    authorize.add_argument("--output", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        if args.command == "bind-rehearsal":
            result = bind_rehearsal(
                args.source_report,
                args.output,
                version=args.version,
                commit=args.commit,
                checksums_path=args.checksums,
                target=args.target,
            )
        elif args.command == "verify":
            result = verify_readiness(
                args.reports_root,
                args.records_root,
                args.evidence_root,
                args.checksums,
                version=args.version,
                commit=args.commit,
            )
            if args.output is not None:
                write_json(args.output, result)
        else:
            result = authorize_candidate(
                args.candidate,
                args.candidate_sha256,
                args.reviews,
                initiator=args.initiator,
                run_id=args.run_id,
                run_attempt=args.run_attempt,
                sole_maintainer=args.sole_maintainer or None,
            )
            write_json(args.output, result)
        print(json.dumps(result, indent=2, sort_keys=True))
        return 0
    except ReadinessError as error:
        print(f"release readiness failed: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
