#!/usr/bin/env python3
"""Regression tests for paired experience metrics and feature selection."""
import unittest

from replay_experience import aggregate, build_experience, check_correct_expectation


def result(case_id, flags, *, skipped=None):
    suggestions = [{"start": 0, "end": 1, "target": "T"} for _ in flags]
    record = {"op": "correct", "gold_count": len(flags), "actual_count": sum(flags),
              "matched_flags": flags, "suggestions_match": all(flags),
              "tp": sum(flags), "fp": 0, "fn": len(flags) - sum(flags),
              "suggestions": [], "text_ok": True, "applied_ok": True}
    return {"id": case_id, "category": "test", "skipped": skipped,
            "steps": [record], "errors": [], "gold": {"expects": [{"suggestions": suggestions}]}}


class MetricsTest(unittest.TestCase):
    def test_only_paired_steps_contribute_to_hand_edit_counts(self):
        new = [result("paired", [True, False]), result("unsupported", [True])]
        old = [result("paired", [False, False]), result("unsupported", [], skipped="baseline_unsupported")]
        totals = aggregate(new, old, "all")["totals"]
        main = totals["hand_edit_simulation"]["main"]
        self.assertEqual((main["old_manual"], main["new_manual"]), (2, 1))
        self.assertEqual((main["old_clicks"], main["new_clicks"]), (0, 1))
        self.assertEqual(main["manual_reduction"], 0.5)
        self.assertEqual(totals["baseline_unsupported_cases"], 1)
        self.assertEqual(totals["paired_cases"], 1)
        self.assertEqual(main["old_total_ops"], main["new_total_ops"])

    def test_half_branch_reports_accept_clicks_and_paired_totals(self):
        new = [result("paired", [True] * 8)]
        old = [result("paired", [False] * 8)]
        totals = aggregate(new, old, "all")["totals"]
        half = totals["hand_edit_simulation"]["half"]
        self.assertEqual(half["old_clicks"], 0)
        self.assertEqual(half["new_clicks"], 4)  # deterministic 50% seed accepts 4/8
        self.assertEqual((half["old_manual"], half["new_manual"]), (8, 4))
        self.assertEqual(half["manual_reduction"], 0.5)
        self.assertEqual(half["old_total_ops"], half["new_total_ops"])

    def test_variant_controls_individual_switches(self):
        exp = build_experience({"session_terms": [{"source": "a", "target": "b", "age_seconds": 1}]}, "all", False, "session_enabled")
        self.assertTrue(exp["session_enabled"])
        self.assertFalse(exp["context_v2"])
        self.assertEqual(len(exp["session_terms"]), 1)
        self.assertEqual(build_experience({}, "all", True), {})

    def test_unauthorized_text_change_is_counted_independently(self):
        new = result("unsafe", [])
        new["steps"][0]["auto_text_change_without_applied"] = True
        self.assertEqual(aggregate([new], [], "all")["totals"]["safety_auto_text_change"], 1)

    def test_rejected_bypass_and_protected_overlap_are_counted(self):
        new = result("unsafe", [])
        new["steps"][0]["rejected_bypass"] = True
        new["steps"][0]["protected_overlap"] = True
        totals = aggregate([new], [], "all")["totals"]
        self.assertEqual(totals["safety_rejected_bypass"], 1)
        self.assertEqual(totals["safety_protected_violations"], 1)

    def test_cross_project_leak_is_counted(self):
        new = result("leak", [])
        new["steps"][0]["cross_project"] = True
        self.assertEqual(aggregate([new], [], "all")["totals"]["safety_cross_project"], 1)

    def test_mislearning_is_counted_for_learn_steps(self):
        new = {
            "id": "mislearn", "category": "mistake_rewrite", "skipped": None,
            "steps": [{"op": "learn", "errors": [], "mislearning": True, "extra_rules": [["等30秒", "等60秒", "pending"]]}],
            "errors": [], "gold": {"expects": [{"op": "learn"}]},
        }
        self.assertEqual(aggregate([new], [], "all")["totals"]["safety_mislearning"], 1)


class SafetyFlagTest(unittest.TestCase):
    def test_check_flags_rejected_cross_project_and_protected(self):
        case = {
            "category": "project_isolation",
            "setup": {
                "rules": [{"source": "坏词", "target": "RejectedT", "state": "rejected"}],
                "projects": {
                    "A": {"terms": [{"source": "甲", "target": "TargetA"}]},
                    "B": {"terms": [{"source": "甲", "target": "TargetB"}]},
                },
            },
            "steps": [],
        }
        text = "安装甲插件"
        step = {"op": "correct", "project_id": "A", "text": text, "mode": "suggest"}
        expect = {
            "expected_text": text,
            "applied_pairs": [],
            "suggestions": [{"start": 6, "end": 9, "source": "甲", "target": "TargetA"}],
            "protected_spans": [[0, 3]],
        }
        # Suggestion range overlaps protected [0,3), targets another project and
        # targets a rejected pair.
        out = {
            "text": text,
            "applied": [],
            "suggestions": [
                {"start": 0, "end": 9, "source": text, "target": "TargetB"},
                {"start": 0, "end": 3, "source": "安装甲", "target": "RejectedT"},
            ],
        }
        rec = check_correct_expectation(step, expect, out, None, case)
        self.assertTrue(rec["cross_project"])
        self.assertTrue(rec["rejected_bypass"])
        self.assertTrue(rec["protected_overlap"])
        self.assertFalse(rec["auto_text_change_without_applied"])


if __name__ == "__main__":
    unittest.main()
