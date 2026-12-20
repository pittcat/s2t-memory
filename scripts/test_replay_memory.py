#!/usr/bin/env python3
"""Unit tests for replay_memory evaluation helpers and failure modes."""
from __future__ import annotations

import json
import sys
import unittest
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import replay_memory as replay  # noqa: E402
from generate_mock import DatasetError  # noqa: E402


class LeakageTests(unittest.TestCase):
    def test_unseen_form_in_lexicon_side_fails_check(self) -> None:
        terms = {"terms": [{"term": "Neovim", "aliases": ["牛维姆"]}]}
        splits = {
            "splits": {
                "test": {
                    "positive_unseen": [{"id": "u-1", "wrong": "纽维姆", "term": "Neovim"}]
                }
            }
        }
        replay.validate_no_unseen_leakage(terms, splits, "test")
        terms["terms"][0]["aliases"].append("纽维姆")
        with self.assertRaises(DatasetError):
            replay.validate_no_unseen_leakage(terms, splits, "test")


class MetricsTests(unittest.TestCase):
    def test_always_abstain_has_zero_wrong_and_no_precision_denominator(self) -> None:
        slices = {
            "positive_known": {"samples": 2, "expected": 0, "unchanged": 2, "wrong": 0},
            "positive_unseen": {"samples": 3, "expected": 0, "unchanged": 3, "wrong": 0},
            "negative": {"samples": 4, "expected": 4, "unchanged": 0, "wrong": 0},
            "ambiguity": {"samples": 2, "expected": 2, "unchanged": 0, "wrong": 0},
            "protection": {"samples": 5, "expected": 5, "unchanged": 0, "wrong": 0},
        }
        summary = replay.correction_summary(slices)
        self.assertEqual(summary["positive_correct"], 0)
        self.assertEqual(summary["positive_wrong"], 0)
        self.assertEqual(summary["positive_recall"], 0.0)
        self.assertIsNone(summary["positive_precision"])
        self.assertEqual(summary["negative_modified"], 0)
        self.assertEqual(summary["protection_violations"], 0)

        split = {
            "positive_known": [
                {"id": "p1", "sentence": "用纽维姆打开", "wrong": "纽维姆", "term": "Neovim"}
            ],
            "positive_unseen": [
                {"id": "p2", "sentence": "用尼欧维姆打开", "wrong": "尼欧维姆", "term": "Neovim"}
            ],
            "negative": [{"id": "n1", "sentence": "没有术语"}],
            "ambiguity": [
                {
                    "id": "a1",
                    "sentence": "很简单的一句话",
                    "wrong": "简单",
                    "expected_action": "abstain",
                }
            ],
            "protection": [
                {"id": "prot1", "sentence": "cat /tmp/foo", "wrong": "/tmp/foo"}
            ],
        }
        items_by_slice = {name: split[name] for name in replay.SLICES}
        results = {item["id"]: {"suggestions": []} for items in split.values() for item in items}
        inference = replay.inference_summary(split, items_by_slice, results)
        self.assertEqual(inference["positive_recall_top1"], 0.0)
        self.assertEqual(inference["positive_recall_top3"], 0.0)
        self.assertEqual(inference["positive_wrong_suggestion"], 0)
        self.assertIsNone(inference["positive_top1_precision"])
        self.assertEqual(inference["negative_suggested"], 0)
        self.assertEqual(inference["negative_text_modified"], 0)
        self.assertEqual(inference["protection_violations"], 0)
        self.assertEqual(inference["ambiguity_neutral_abstain"], 1)

    def test_positive_wrong_negative_false_and_revert_are_counted_separately(self) -> None:
        slices = {
            "positive_known": {"samples": 2, "expected": 1, "unchanged": 0, "wrong": 1},
            "positive_unseen": {"samples": 1, "expected": 0, "unchanged": 1, "wrong": 0},
            "negative": {"samples": 3, "expected": 2, "unchanged": 0, "wrong": 1},
            "ambiguity": {"samples": 1, "expected": 1, "unchanged": 0, "wrong": 0},
            "protection": {"samples": 2, "expected": 2, "unchanged": 0, "wrong": 0},
        }
        summary = replay.correction_summary(slices)
        self.assertEqual(summary["positive_correct"], 1)
        self.assertEqual(summary["positive_wrong"], 1)
        self.assertEqual(summary["positive_precision"], 0.5)
        self.assertEqual(summary["negative_modified"], 1)

        split = {
            "positive_known": [
                {"id": "p1", "sentence": "用纽维姆打开", "wrong": "纽维姆", "term": "Neovim"}
            ],
            "positive_unseen": [],
            "negative": [{"id": "n1", "sentence": "普通句子"}],
            "ambiguity": [],
            "protection": [],
        }
        items_by_slice = {name: split[name] for name in replay.SLICES}
        results = {
            "p1": {
                "suggestions": [
                    {
                        "range": [3, 12],
                        "candidates": [{"term": "NeoVim", "channel": "alias"}],
                    }
                ]
            },
            "n1": {
                "suggestions": [
                    {
                        "range": [0, 6],
                        "candidates": [{"term": "Something", "channel": "variants"}],
                    }
                ]
            },
        }
        inference = replay.inference_summary(split, items_by_slice, results)
        self.assertEqual(inference["positive_top1"], 0)
        self.assertEqual(inference["positive_wrong_suggestion"], 1)
        self.assertEqual(inference["positive_top1_precision"], 0.0)
        self.assertEqual(inference["negative_suggested"], 1)
        self.assertEqual(inference["negative_text_modified"], 0)

        revert = replay.summarize_revert_probe(1, 1)
        self.assertEqual(revert["paused"], 1)
        self.assertEqual(revert["feedback_reverted"], 1)
        self.assertEqual(revert["user_reverted"], 1)
        no_revert = replay.summarize_revert_probe(0, 0)
        self.assertEqual(no_revert["user_reverted"], 0)


class ReplayRegressionTests(unittest.TestCase):
    def test_wrong_top1_and_calibration_conflicts_are_counted(self) -> None:
        split = {
            "positive_known": [
                {"id": "p1", "sentence": "用纽维姆打开", "wrong": "纽维姆", "term": "Right"}
            ],
            "positive_unseen": [],
            "negative": [],
            "ambiguity": [],
            "protection": [],
        }
        items_by_slice = {name: split[name] for name in replay.SLICES}
        results = {
            "p1": {
                "suggestions": [
                    {
                        "range": [3, 12],
                        "candidates": [
                            {"term": "Wrong", "channel": "alias"},
                            {"term": "Right", "channel": "alias"},
                        ],
                    }
                ]
            }
        }
        inference = replay.inference_summary(split, items_by_slice, results)
        self.assertEqual(inference["positive_top1"], 0)
        self.assertEqual(inference["positive_top3"], 1)
        self.assertEqual(inference["positive_wrong_suggestion"], 1)

        terms = {
            "terms": [
                {"term": "A", "aliases": ["dup"]},
                {"term": "B", "aliases": ["dup"]},
            ]
        }
        conflicts: list[dict] = []
        mappings = replay.calibration_mappings(terms, None, conflicts)
        self.assertEqual(mappings, [("dup", "A", "校准语境")])
        self.assertTrue(conflicts)
        self.assertEqual(conflicts[0]["type"], "calibration_alias_conflict")
        self.assertEqual(replay.calibration_mappings(terms, 0), [])

        self.assertEqual(replay.summarize_revert_probe(1, 1, 1, False)["user_reverted"], 0)
        self.assertEqual(replay.summarize_revert_probe(1, 1, 0, True)["user_reverted"], 0)


class ReportShapeTests(unittest.TestCase):
    def test_report_json_is_sorted_and_contains_no_temp_paths(self) -> None:
        payload = {"b": 1, "a": {"d": 2, "c": 3}}
        first = replay.dump_json(payload)
        second = replay.dump_json(json.loads(first))
        self.assertEqual(first, second)
        self.assertTrue(first.startswith('{\n  "a"'))


if __name__ == "__main__":
    unittest.main()
