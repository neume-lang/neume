from __future__ import annotations

import hashlib
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[3]
SCRIPT = ROOT / "scripts/verify-release-readiness.py"
SPEC = importlib.util.spec_from_file_location("release_readiness", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
readiness = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = readiness
SPEC.loader.exec_module(readiness)

VERSION = "1.0.0"
COMMIT = "a" * 40


def write_json(path: Path, value: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")


class AcceptedFixture:
    def __init__(self, root: Path, *, version: str = VERSION):
        self.version = version
        self.root = root
        self.reports = root / "reports"
        self.records = root / "records"
        self.evidence = root / "readiness"
        self.records.mkdir(parents=True)
        self.evidence.mkdir(exist_ok=True)
        self.checksums = root / "SHA256SUMS"
        self.artifact_digests: dict[str, str] = {}
        for target in sorted(readiness.EXPECTED_TARGETS):
            name = f"neume-{target}.bin"
            self.artifact_digests[name] = hashlib.sha256(name.encode()).hexdigest()
        self.checksums.write_text(
            "".join(
                f"{digest}  {name}\n"
                for name, digest in sorted(self.artifact_digests.items())
            ),
            encoding="utf-8",
        )
        self.checksum_digest = readiness.sha256(self.checksums)
        for target in sorted(readiness.EXPECTED_TARGETS):
            name = f"neume-{target}.bin"
            source = root / "source" / target / "rehearsal-report.json"
            checks = sorted(readiness.REQUIRED_REHEARSAL_CHECKS)
            if target == "x86_64-unknown-linux-gnu":
                checks.extend(sorted(readiness.REQUIRED_LINUX_REHEARSAL_CHECKS))
            write_json(
                source,
                {
                    "schema_version": 1,
                    "version": self.version,
                    "target": target,
                    "status": "repository_ready_checks_passed",
                    "release_signoff": False,
                    "artifacts": [
                        {"name": name, "sha256": self.artifact_digests[name]}
                    ],
                    "checks": checks,
                    "blocked": [],
                },
            )
            destination = self.reports / target / "readiness-rehearsal-report.json"
            readiness.bind_rehearsal(
                source,
                destination,
                version=self.version,
                commit=COMMIT,
                checksums_path=self.checksums,
                target=target,
            )
        for item in sorted(readiness.EXPECTED_ITEMS):
            artifact = self.evidence / "artifacts" / f"{item}.json"
            write_json(
                artifact,
                {
                    "schema_version": 1,
                    "item": item,
                    "status": "accepted",
                    "candidate_commit": COMMIT,
                },
            )
            record = {
                "schema_version": 1,
                "kind": "neume_release_readiness_evidence",
                "item": item,
                "status": "accepted",
                "candidate": {
                    "version": self.version,
                },
                "evidence": {
                    "path": f"artifacts/{item}.json",
                    "sha256": readiness.sha256(artifact),
                },
                "review": {
                    "status": "approved",
                    "reviewers": ["release maintainer"],
                    "reviewed_at": "2026-07-31T18:00:00Z",
                    "decision_ref": f"https://neume.dev/release-decisions/{item}",
                },
                "notes": ["Exact candidate evidence reviewed and accepted."],
            }
            write_json(self.records / f"{item}.json", record)

    def verify(self) -> dict:
        return readiness.verify_readiness(
            self.reports,
            self.records,
            self.evidence,
            self.checksums,
            version=self.version,
            commit=COMMIT,
        )

    def read_bound(self, target: str) -> tuple[Path, dict]:
        path = self.reports / target / "readiness-rehearsal-report.json"
        return path, readiness.read_json(path)

    def rewrite_bound(self, target: str, value: dict) -> None:
        path = self.reports / target / "readiness-rehearsal-report.json"
        path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")

    def read_record(self, item: str) -> tuple[Path, dict]:
        path = self.records / f"{item}.json"
        return path, readiness.read_json(path)


class ReleaseReadinessTests(unittest.TestCase):
    def test_exact_complete_candidate_is_prepared_for_a_separate_review(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            fixture = AcceptedFixture(Path(temporary))
            result = fixture.verify()
            self.assertEqual(result["status"], "awaiting_approval")
            self.assertEqual(set(result["clean_host_targets"]), readiness.EXPECTED_TARGETS)
            self.assertEqual(
                {entry["item"] for entry in result["evidence"]}, readiness.EXPECTED_ITEMS
            )

    def test_binding_preserves_nonready_rehearsal_for_branch_construction(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            fixture = AcceptedFixture(Path(temporary))
            target = sorted(readiness.EXPECTED_TARGETS)[0]
            source = fixture.root / "branch-rehearsal.json"
            name = f"neume-{target}.bin"
            write_json(
                source,
                {
                    "schema_version": 1,
                    "version": VERSION,
                    "target": target,
                    "status": "repository_ready_checks_passed",
                    "release_signoff": False,
                    "artifacts": [
                        {"name": name, "sha256": fixture.artifact_digests[name]}
                    ],
                    "checks": ["installed_paths"],
                    "blocked": [],
                },
            )
            output = fixture.root / "branch-bound.json"
            bound = readiness.bind_rehearsal(
                source,
                output,
                version=VERSION,
                commit=COMMIT,
                checksums_path=fixture.checksums,
                target=target,
            )
            self.assertFalse(bound["report"]["release_signoff"])
            self.assertTrue(output.is_file())

    def test_missing_malformed_unknown_and_duplicate_reports_fail_closed(self) -> None:
        mutations = ("missing", "malformed", "unknown", "duplicate")
        for mutation in mutations:
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as temporary:
                fixture = AcceptedFixture(Path(temporary))
                targets = sorted(readiness.EXPECTED_TARGETS)
                path, bound = fixture.read_bound(targets[0])
                if mutation == "missing":
                    path.unlink()
                elif mutation == "malformed":
                    path.write_text("{", encoding="utf-8")
                elif mutation == "unknown":
                    bound["target"] = "unknown-target"
                    bound["report"]["target"] = "unknown-target"
                    bound["source_report_sha256"] = readiness.canonical_json_sha256(
                        bound["report"]
                    )
                    fixture.rewrite_bound(targets[0], bound)
                else:
                    other = targets[1]
                    bound["target"] = other
                    bound["report"]["target"] = other
                    bound["source_report_sha256"] = readiness.canonical_json_sha256(
                        bound["report"]
                    )
                    fixture.rewrite_bound(targets[0], bound)
                with self.assertRaises(readiness.ReadinessError):
                    fixture.verify()

    def test_invalid_automated_observations_fail_closed(self) -> None:
        cases = (
            ("status", "accepted"),
            ("release_signoff", True),
            ("blocked", None),
            ("blocked", [{"surface": "wheel", "reason": "Import failed"}]),
            ("blocked", [{"surface": "ableton_extension", "blocked_by": "ABL-003"}]),
        )
        for field, value in cases:
            with self.subTest(field=field), tempfile.TemporaryDirectory() as temporary:
                fixture = AcceptedFixture(Path(temporary))
                target = sorted(readiness.EXPECTED_TARGETS)[0]
                _, bound = fixture.read_bound(target)
                bound["report"][field] = value
                bound["source_report_sha256"] = readiness.canonical_json_sha256(bound["report"])
                fixture.rewrite_bound(target, bound)
                with self.assertRaises(readiness.ReadinessError):
                    fixture.verify()

    def test_prepared_candidate_must_cover_every_required_rehearsal_check(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            fixture = AcceptedFixture(Path(temporary))
            target = sorted(readiness.EXPECTED_TARGETS)[0]
            _, bound = fixture.read_bound(target)
            bound["report"]["checks"].remove("audio_profile")
            bound["source_report_sha256"] = readiness.canonical_json_sha256(bound["report"])
            fixture.rewrite_bound(target, bound)
            with self.assertRaisesRegex(readiness.ReadinessError, "required checks"):
                fixture.verify()

    def test_candidate_and_checksum_tampering_fail_closed(self) -> None:
        fields = ("version", "commit", "checksum_manifest_sha256")
        replacements = ("0.1.1", "b" * 40, "c" * 64)
        for field, replacement in zip(fields, replacements):
            with self.subTest(field=field), tempfile.TemporaryDirectory() as temporary:
                fixture = AcceptedFixture(Path(temporary))
                target = sorted(readiness.EXPECTED_TARGETS)[0]
                _, bound = fixture.read_bound(target)
                bound["candidate"][field] = replacement
                fixture.rewrite_bound(target, bound)
                with self.assertRaises(readiness.ReadinessError):
                    fixture.verify()

    def test_report_artifact_digest_must_match_checksum_manifest(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            fixture = AcceptedFixture(Path(temporary))
            target = sorted(readiness.EXPECTED_TARGETS)[0]
            _, bound = fixture.read_bound(target)
            bound["report"]["artifacts"][0]["sha256"] = "d" * 64
            bound["source_report_sha256"] = readiness.canonical_json_sha256(bound["report"])
            fixture.rewrite_bound(target, bound)
            with self.assertRaisesRegex(readiness.ReadinessError, "SHA256SUMS"):
                fixture.verify()

    def test_missing_unknown_and_nonready_records_fail_closed(self) -> None:
        mutations = ("missing", "unknown", "not_ready")
        for mutation in mutations:
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as temporary:
                fixture = AcceptedFixture(Path(temporary))
                path, record = fixture.read_record("OPS-001")
                if mutation == "missing":
                    path.unlink()
                elif mutation == "unknown":
                    write_json(fixture.records / "UNKNOWN.json", record)
                else:
                    record["status"] = "not_ready"
                    write_json(path.with_suffix(".replacement"), record)
                    path.unlink()
                    path.with_suffix(".replacement").rename(path)
                with self.assertRaises(readiness.ReadinessError):
                    fixture.verify()

    def test_record_candidate_version_must_match(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            fixture = AcceptedFixture(Path(temporary))
            path, record = fixture.read_record("REL-007")
            record["candidate"]["version"] = "0.1.1"
            path.write_text(json.dumps(record, indent=2, sort_keys=True) + "\n", encoding="utf-8")
            with self.assertRaisesRegex(readiness.ReadinessError, "candidate version"):
                fixture.verify()

    def test_evidence_tampering_escape_symlink_and_oversize_fail_closed(self) -> None:
        mutations = ("tamper", "escape", "symlink", "oversize")
        for mutation in mutations:
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as temporary:
                fixture = AcceptedFixture(Path(temporary))
                record_path, record = fixture.read_record("GOV-001")
                artifact = fixture.evidence / record["evidence"]["path"]
                if mutation == "tamper":
                    artifact.write_text("tampered\n", encoding="utf-8")
                elif mutation == "escape":
                    record["evidence"]["path"] = "../outside.json"
                    write_json(record_path.with_suffix(".replacement"), record)
                    record_path.unlink()
                    record_path.with_suffix(".replacement").rename(record_path)
                elif mutation == "symlink":
                    target = fixture.root / "outside.json"
                    target.write_text("outside\n", encoding="utf-8")
                    artifact.unlink()
                    artifact.symlink_to(target)
                    record["evidence"]["sha256"] = readiness.sha256(target)
                    write_json(record_path.with_suffix(".replacement"), record)
                    record_path.unlink()
                    record_path.with_suffix(".replacement").rename(record_path)
                else:
                    artifact.write_bytes(b"x" * (readiness.MAX_EVIDENCE_BYTES + 1))
                    record["evidence"]["sha256"] = readiness.sha256(artifact)
                    write_json(record_path.with_suffix(".replacement"), record)
                    record_path.unlink()
                    record_path.with_suffix(".replacement").rename(record_path)
                with self.assertRaises(readiness.ReadinessError):
                    fixture.verify()

    def test_placeholder_unknown_key_and_duplicate_key_fail_closed(self) -> None:
        for mutation in ("placeholder", "unknown_key", "duplicate_key"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as temporary:
                fixture = AcceptedFixture(Path(temporary))
                path, record = fixture.read_record("ACC-001")
                if mutation == "placeholder":
                    record["review"]["decision_ref"] = "TODO"
                    write_json(path.with_suffix(".replacement"), record)
                    path.unlink()
                    path.with_suffix(".replacement").rename(path)
                elif mutation == "unknown_key":
                    record["unexpected"] = True
                    write_json(path.with_suffix(".replacement"), record)
                    path.unlink()
                    path.with_suffix(".replacement").rename(path)
                else:
                    path.write_text(
                        '{"schema_version":1,"schema_version":1}\n', encoding="utf-8"
                    )
                with self.assertRaises(readiness.ReadinessError):
                    fixture.verify()

    def test_malformed_checksum_and_oversized_json_fail_closed(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            malformed = root / "SHA256SUMS"
            malformed.write_text("not a checksum\n", encoding="utf-8")
            with self.assertRaises(readiness.ReadinessError):
                readiness.parse_checksums(malformed)
            oversized = root / "oversized.json"
            oversized.write_bytes(b" " * (readiness.MAX_JSON_BYTES + 1))
            with self.assertRaises(readiness.ReadinessError):
                readiness.read_json(oversized)

    def test_checked_readiness_records_match_their_review_state(self) -> None:
        evidence_root = ROOT / "release/readiness"
        records = evidence_root / "evidence"
        self.assertEqual(
            {path.name for path in records.glob("*.json")},
            {f"{item}.json" for item in readiness.EXPECTED_ITEMS},
        )
        for path in records.glob("*.json"):
            record = readiness.read_json(path)
            self.assertEqual(record["item"], path.stem)
            if record["status"] == "accepted":
                version = readiness.exact_version(record["candidate"]["version"], "record version")
                readiness.validate_record(
                    record,
                    expected_item=path.stem,
                    expected_version=version,
                    evidence_root=evidence_root,
                )
            else:
                self.assertEqual(record["status"], "not_ready")
                self.assertEqual(record["review"]["status"], "not_reviewed")
                self.assertIsNone(record["candidate"]["version"])

    def test_unreviewed_stable_record_rejects_an_otherwise_valid_candidate(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            fixture = AcceptedFixture(Path(temporary))
            path, record = fixture.read_record("OPS-001")
            write_json(path, {**record, "status": "not_ready"})
            with self.assertRaisesRegex(readiness.ReadinessError, "OPS-001 status must be accepted"):
                fixture.verify()

    def test_prerelease_keeps_unverified_evidence_visible_without_blocking(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            fixture = AcceptedFixture(Path(temporary), version="0.1.0")
            path, record = fixture.read_record("OPS-001")
            write_json(path, {**record, "status": "not_ready"})
            (fixture.records / "ACC-001.json").unlink()
            path, record = fixture.read_record("GOV-001")
            write_json(path, {**record, "candidate": {"version": "0.0.1"}})

            result = fixture.verify()
            states = {entry["item"]: entry["status"] for entry in result["evidence"]}
            self.assertEqual(states, {
                "ACC-001": "advisory_pending",
                "GOV-001": "advisory_pending",
                "OPS-001": "advisory_pending",
                "REL-007": "accepted",
            })

            path, record = fixture.read_record("REL-007")
            write_json(path, {**record, "status": "not_ready"})
            with self.assertRaisesRegex(readiness.ReadinessError, "REL-007 status must be accepted"):
                fixture.verify()

    def test_approval_binds_exact_candidate_and_run(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            fixture = AcceptedFixture(Path(temporary))
            candidate = fixture.root / "release-candidate.json"
            reviews = fixture.root / "reviews.json"
            write_json(candidate, fixture.verify())
            digest = readiness.sha256(candidate)
            approval = {
                "state": "approved",
                "environments": [readiness.APPROVAL_ENVIRONMENT],
                "reviewer": "separate-reviewer",
                "reviewer_type": "User",
            }
            write_json(reviews, {"reviews": [approval]})
            result = readiness.authorize_candidate(
                candidate, digest, reviews, initiator="operator", run_id="123", run_attempt="1"
            )
            self.assertEqual(result["status"], "accepted")
            self.assertEqual(result["approval"]["prepared_candidate_sha256"], digest)
            self.assertEqual(result["approval"]["reviewers"], ["separate-reviewer"])

            for review in (
                [],
                [{**approval, "reviewer": "Operator"}],
                [{**approval, "environments": ["other"]}],
                [{**approval, "reviewer_type": "Bot"}],
                [approval, {**approval, "state": "rejected"}],
            ):
                with self.subTest(review=review):
                    write_json(reviews, {"reviews": review})
                    with self.assertRaises(readiness.ReadinessError):
                        readiness.authorize_candidate(
                            candidate, digest, reviews, initiator="operator", run_id="123", run_attempt="1"
                        )

            write_json(reviews, {"reviews": [approval]})
            for candidate_digest, attempt in (("0" * 64, "1"), (digest, "2")):
                with self.subTest(attempt=attempt):
                    with self.assertRaises(readiness.ReadinessError):
                        readiness.authorize_candidate(
                            candidate, candidate_digest, reviews, initiator="operator", run_id="123", run_attempt=attempt
                        )

    def test_sole_maintainer_still_needs_recorded_human_approval(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            fixture = AcceptedFixture(Path(temporary))
            candidate = fixture.root / "release-candidate.json"
            reviews = fixture.root / "reviews.json"
            write_json(candidate, fixture.verify())
            digest = readiness.sha256(candidate)
            approval = {
                "state": "approved",
                "environments": [readiness.APPROVAL_ENVIRONMENT],
                "reviewer": "Operator",
                "reviewer_type": "User",
            }
            write_json(reviews, {"reviews": [approval]})
            result = readiness.authorize_candidate(
                candidate, digest, reviews,
                initiator="operator", run_id="123", run_attempt="1", sole_maintainer="OPERATOR",
            )
            self.assertEqual(result["approval"]["reviewers"], ["Operator"])
            self.assertEqual(result["approval"]["prepared_candidate_sha256"], digest)

            for history, maintainer in (
                ([approval], "different-maintainer"),
                ([{**approval, "reviewer_type": "Bot"}], "operator"),
                ([{**approval, "environments": ["other"]}], "operator"),
                ([approval, {**approval, "state": "rejected"}], "operator"),
                ([], "operator"),
            ):
                with self.subTest(history=history, maintainer=maintainer):
                    write_json(reviews, {"reviews": history})
                    with self.assertRaises(readiness.ReadinessError):
                        readiness.authorize_candidate(
                            candidate, digest, reviews,
                            initiator="operator", run_id="123", run_attempt="1", sole_maintainer=maintainer,
                        )

    def test_workflow_has_one_tag_gate_for_every_publisher(self) -> None:
        workflow = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")

        def job(name: str) -> str:
            start = workflow.index(f"  {name}:\n")
            match = next(
                (
                    index
                    for index in range(start + 1, len(workflow))
                    if workflow.startswith("\n  ", index)
                    and index + 3 < len(workflow)
                    and workflow[index + 3] not in " \n"
                ),
                len(workflow),
            )
            return workflow[start:match]

        self.assertIn('--repo "$GITHUB_REPOSITORY"', job("publish-release"))

        preparation = job("release-candidate")
        self.assertIn("pattern: release-rehearsal-*", preparation)
        self.assertIn("verify-release-readiness.py verify", preparation)
        self.assertIn("name: release-candidate", preparation)
        gate = job("release-readiness")
        self.assertIn("if: github.ref_type == 'tag'", gate)
        self.assertIn("name: release-acceptance", gate)
        self.assertIn("verify-release-readiness.py authorize", gate)
        self.assertIn("release-readiness-result", gate)
        self.assertNotIn("actions/checkout", gate)
        for publisher in (
            "publish-release",
            "publish-python",
            "publish-rust",
            "publish-extension",
            "publish-pages",
        ):
            block = job(publisher)
            self.assertIn("release-readiness", block, publisher)
            self.assertIn("if: github.ref_type == 'tag'", block, publisher)


if __name__ == "__main__":
    unittest.main()
