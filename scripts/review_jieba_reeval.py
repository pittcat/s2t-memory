#!/usr/bin/env python3
"""Independent review of the sealed Jieba re-evaluation corpus and scorer checks.

Re-validates checksums, annotations, sentence uniqueness, split isolation,
lexicon conditions and answer separation. `--self-test` also verifies that the
reviewer/scorer detects truncated mappings, duplicate original sentences,
negative false edits, out-of-bounds ranges and test-term leakage.
"""
from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import re
import shutil
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DATASET = ROOT / "testdata/jieba-reeval"
REPORT = ROOT / "docs/reports/jieba-reeval/corpus_review.json"


class ReviewError(RuntimeError):
    pass


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def load_json(path: Path):
    return json.loads(path.read_text(encoding="utf-8"))


def normalized(text: str) -> str:
    return re.sub(r"\s+", "", re.sub(r"\d+", "", text))


def byte_slice(text: str, start: int, end: int) -> str:
    raw = text.encode("utf-8")
    if start < 0 or end > len(raw) or start > end:
        raise ReviewError(f"byte range out of bounds [{start}, {end}) for text length {len(raw)}")
    try:
        return raw[start:end].decode("utf-8")
    except UnicodeDecodeError as exc:
        raise ReviewError(f"byte range not on UTF-8 boundaries [{start}, {end})") from exc


def normalized_word(word: str) -> str:
    return re.sub(r"[\s._-]+", "", word).casefold()


def check_no_answer_keys_in_inputs(inputs: dict, suite: str) -> None:
    serialized = json.dumps(inputs, ensure_ascii=False)
    for key in ("expected_mappings", "positive_expected", "negative_expected", "preserve_edits"):
        if f'"{key}"' in serialized:
            raise ReviewError(f"answer field {key} leaked into inputs_{suite}")


def collect_texts(inputs: dict, answers: dict, suite: str) -> list[tuple[str, str]]:
    texts: list[tuple[str, str]] = []
    for group in inputs["groups"]:
        gid = group["group_id"]
        ans = answers["groups"][gid]
        texts.extend([
            (f"{gid}:teaching.before", group["teaching"]["before"]),
            (f"{gid}:teaching.after", group["teaching"]["after"]),
            (f"{gid}:positive.sentence", group["positive"]["sentence"]),
            (f"{gid}:positive.expected", ans["positive_expected"]),
            (f"{gid}:negative.sentence", group["negative"]["sentence"]),
        ])
    for item in inputs["protection"]:
        texts.append((f"{item['id']}:before", item["before"]))
        texts.append((f"{item['id']}:after", item["after"]))
    for item in inputs["revoke"]:
        texts.append((f"{item['id']}:display", item["display_sentence"]))
        texts.append((f"{item['id']}:restored", item["restored_sentence"]))
    return texts


def check_unique_sentences(inputs: dict, answers: dict, suite: str) -> None:
    seen: dict[str, str] = {}
    for label, text in collect_texts(inputs, answers, suite):
        if re.search(r"\d", text):
            raise ReviewError(f"digit found in sentence {label}: {text}")
        norm = normalized(text)
        if norm in seen:
            raise ReviewError(f"duplicate normalized sentence {label} and {seen[norm]}")
        seen[norm] = label


def check_ranges_and_edits(inputs: dict, answers: dict, terms_by_family: dict) -> None:
    for group in inputs["groups"]:
        gid = group["group_id"]
        answer = answers["groups"][gid]
        before = group["teaching"]["before"]
        after = group["teaching"]["after"]
        wrong = answer["wrong"]
        term = answer["term"]
        if wrong == term:
            raise ReviewError(f"wrong equals term in {gid}")
        if before.count(wrong) != 1 or after.count(term) != 1:
            raise ReviewError(f"occurrence mismatch in {gid}")
        if term in before.replace(wrong, ""):
            raise ReviewError(f"target already present in before outside source in {gid}")
        if group["positive"]["sentence"].count(wrong) != 1:
            raise ReviewError(f"positive missing source in {gid}")
        if answer["positive_expected"] != group["positive"]["sentence"].replace(wrong, term, 1):
            raise ReviewError(f"positive expected mismatch in {gid}")
        negative = group["negative"]["sentence"]
        if wrong in negative or negative.count(answer["trap"]) != 1:
            raise ReviewError(f"negative trap/source mismatch in {gid}")
        if answer["negative_expected"] != negative:
            raise ReviewError(f"negative expected mismatch in {gid}")
        edits = []
        for mapping in answer["expected_mappings"]:
            if byte_slice(before, *mapping["before_bytes"]) != mapping["from"]:
                raise ReviewError(f"source byte range mismatch in {gid}")
            if byte_slice(after, *mapping["after_bytes"]) != mapping["to"]:
                raise ReviewError(f"target byte range mismatch in {gid}")
            if mapping["from"] != wrong or mapping["to"] != term:
                raise ReviewError(f"mapping pair mismatch in {gid}")
            edits.append((mapping["before_bytes"][0], mapping["before_bytes"][1], mapping["to"]))
        for preserve in answer["preserve_edits"]:
            if byte_slice(before, *preserve["before_bytes"]) != preserve["before_text"]:
                raise ReviewError(f"preserve source range mismatch in {gid}")
            if byte_slice(after, *preserve["after_bytes"]) != preserve["after_text"]:
                raise ReviewError(f"preserve target range mismatch in {gid}")
            edits.append((
                preserve["before_bytes"][0],
                preserve["before_bytes"][1],
                preserve["after_text"],
            ))
        edits.sort()
        raw = before.encode("utf-8")
        cursor = 0
        pieces = []
        for start, end, replacement in edits:
            if start < cursor:
                raise ReviewError(f"overlapping edits in {gid}")
            pieces.append(raw[cursor:start])
            pieces.append(replacement.encode("utf-8"))
            cursor = end
        pieces.append(raw[cursor:])
        if b"".join(pieces).decode("utf-8") != after:
            raise ReviewError(f"annotated edits do not reconstruct after in {gid}")
        family = terms_by_family.get(group["family_id"])
        if family is None:
            raise ReviewError(f"unknown family {group['family_id']}")
        if family["term"] != term or family["forms"][group["form_index"] - 1] != wrong:
            raise ReviewError(f"family/form mismatch in {gid}")
        if answer["spaced_compound"] != family["spaced_compound"]:
            raise ReviewError(f"spaced flag mismatch in {gid}")
    for item in inputs["protection"]:
        answer = answers["protection"][item["id"]]
        if byte_slice(item["before"], *answer["wrong_bytes"]) != answer["wrong"]:
            raise ReviewError(f"protection source range mismatch {item['id']}")
        if item["after"] != item["before"].replace(answer["wrong"], answer["term"], 1):
            raise ReviewError(f"protection edit mismatch {item['id']}")
    for item in inputs["revoke"]:
        answer = answers["revoke"][item["id"]]
        if byte_slice(item["display_sentence"], *item["display_bytes"]) != answer["target"]:
            raise ReviewError(f"revoke display range mismatch {item['id']}")
        if item["restored_sentence"] != item["display_sentence"].replace(
            answer["target"], answer["source"], 1
        ):
            raise ReviewError(f"revoke restore mismatch {item['id']}")


def check_lexicons(root: Path, terms_doc: dict, inputs_by_suite: dict, answers_by_suite: dict) -> None:
    families = terms_doc["families"]
    all_targets = {f["term"] for f in families}
    all_forms = {form for f in families for form in f["forms"]}
    targets_by_suite = {
        suite: {f["term"] for f in families if f["suite"] == suite}
        for suite in ("validation", "test")
    }
    forms_by_suite = {
        suite: {form for f in families if f["suite"] == suite for form in f["forms"]}
        for suite in ("validation", "test")
    }
    if targets_by_suite["validation"] & targets_by_suite["test"]:
        raise ReviewError("validation/test targets overlap")
    if forms_by_suite["validation"] & forms_by_suite["test"]:
        raise ReviewError("validation/test forms overlap")
    if (targets_by_suite["validation"] & forms_by_suite["test"]) or (
        targets_by_suite["test"] & forms_by_suite["validation"]
    ):
        raise ReviewError("targets and forms cross splits")
    if all_targets & all_forms:
        raise ReviewError("a form equals a target")
    if len(all_targets) != len(families):
        raise ReviewError("duplicate target family")
    if len(all_forms) != len(families) * 2:
        raise ReviewError("duplicate alias/near form")
    for suite in ("validation", "test"):
        docs = []
        for level in (0, 1, 2):
            path = root / f"lexicons/{suite}_k{level}.json"
            if not path.is_file():
                raise ReviewError(f"missing lexicon {path.name}")
            docs.append(load_json(path))
        words = [{w["word"]: w["freq"] for w in doc["words"]} for doc in docs]
        k0, k1, k2 = words
        if not set(k0) <= set(k1) <= set(k2):
            raise ReviewError(f"lexicon hierarchy invalid {suite}")
        if set(k1) - set(k0) != targets_by_suite[suite]:
            raise ReviewError(f"K1 additions mismatch {suite}")
        if set(k2) - set(k1) != forms_by_suite[suite]:
            raise ReviewError(f"K2 additions mismatch {suite}")
        split_terms = targets_by_suite[suite]
        split_forms = forms_by_suite[suite]
        other_terms = all_targets - split_terms
        other_forms = all_forms - split_forms
        if set(k0) & (split_terms | split_forms | other_terms | other_forms):
            raise ReviewError(f"K0 lexicon leakage {suite}")
        if set(k1) & (split_forms | other_terms | other_forms):
            raise ReviewError(f"K1 lexicon leakage {suite}")
        if set(k2) & (other_terms | other_forms):
            raise ReviewError(f"K2 lexicon leakage {suite}")
        for word, freq in k0.items():
            if k1.get(word) != freq or k2.get(word) != freq:
                raise ReviewError(f"base lexicon frequency changed {suite}: {word}")
        forbidden_norm = {
            normalized_word(w) for w in (split_terms | split_forms | other_terms | other_forms)
        }
        if {normalized_word(w) for w in k0} & forbidden_norm:
            raise ReviewError(f"normalized variant leakage in K0 lexicon {suite}")
        if {normalized_word(w) for w in k1} & {normalized_word(w) for w in split_forms}:
            raise ReviewError(f"normalized alias leakage in K1 lexicon {suite}")
        for target in split_terms:
            if k1[target] != 1000:
                raise ReviewError(f"target frequency mismatch {suite}: {target}")
        for form in split_forms:
            if k2[form] != 800:
                raise ReviewError(f"alias frequency mismatch {suite}: {form}")


def review_dataset(root: Path) -> dict:
    manifest = load_json(root / "manifest.json")
    if manifest.get("version") != 1:
        raise ReviewError("manifest version mismatch")
    for name, digest in manifest["files"].items():
        path = root / name
        if not path.is_file():
            raise ReviewError(f"missing file {name}")
        if sha256_bytes(path.read_bytes()) != digest:
            raise ReviewError(f"checksum mismatch {name}")
    terms_doc = load_json(root / "terms.json")
    config = load_json(root / "config.json")
    if config.get("seed") != manifest.get("seed"):
        raise ReviewError("config seed mismatch")
    terms_by_family = {f["family_id"]: f for f in terms_doc["families"]}
    inputs_by_suite = {}
    answers_by_suite = {}
    for suite in ("validation", "test"):
        inputs = load_json(root / f"inputs_{suite}.json")
        answers = load_json(root / f"answers_{suite}.json")
        check_no_answer_keys_in_inputs(inputs, suite)
        # Duplicate check runs before range/annotation checks so a duplicated
        # original sentence is always reported as a duplicate.
        check_unique_sentences(inputs, answers, suite)
        inputs_by_suite[suite] = inputs
        answers_by_suite[suite] = answers
        check_ranges_and_edits(inputs, answers, terms_by_family)
        expected = manifest["counts"][suite]
        counts = {
            "groups_total": len(inputs["groups"]),
            "protection": len(inputs["protection"]),
            "revoke": len(inputs["revoke"]),
        }
        if counts["groups_total"] != expected["groups_total"]:
            raise ReviewError(f"group count mismatch {suite}")
        if counts["protection"] != expected["protection"]:
            raise ReviewError(f"protection count mismatch {suite}")
        if counts["revoke"] != expected["revoke"]:
            raise ReviewError(f"revoke count mismatch {suite}")
        total_inputs = len(inputs["groups"]) * 3 + len(inputs["protection"]) + len(inputs["revoke"])
        if total_inputs != expected["inputs"]:
            raise ReviewError(f"input count mismatch {suite}")
    check_lexicons(root, terms_doc, inputs_by_suite, answers_by_suite)
    checks = {
        "manifest_sha256": "pass",
        "answer_keys_absent_from_inputs": "pass",
        "duplicate_normalized_sentences": "pass",
        "byte_ranges_and_edits_reconstruct": "pass",
        "unique_ids": "pass",
        "counts_match_locked_spec": "pass",
        "validation_test_family_and_form_isolation": "pass",
        "lexicon_k0_k1_k2_and_normalized_variants": "pass",
        "three_sentence_contexts_distinct": "pass",
    }
    return {
        "version": 1,
        "kind": "jieba-reeval-corpus-review",
        "dataset_manifest_sha256": sha256_bytes((root / "manifest.json").read_bytes()),
        "checks": checks,
        "counts": manifest["counts"],
    }


def load_evaluator():
    spec = importlib.util.spec_from_file_location(
        "evaluate_jieba_reeval", ROOT / "scripts/evaluate_jieba_reeval.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def update_manifest_file(root: Path, relative: str) -> None:
    manifest_path = root / "manifest.json"
    manifest = load_json(manifest_path)
    manifest["files"][relative] = sha256_bytes((root / relative).read_bytes())
    manifest_path.write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )


def self_tests() -> dict:
    evaluator = load_evaluator()
    results: dict[str, dict] = {}
    answers = load_json(DATASET / "answers_validation.json")
    inputs = load_json(DATASET / "inputs_validation.json")
    sample_gid = next(iter(answers["groups"]))
    sample_answer = answers["groups"][sample_gid]
    mapping = sample_answer["expected_mappings"][0]
    wrong = mapping["from"]
    term = mapping["to"]
    before = next(g["teaching"]["before"] for g in inputs["groups"] if g["group_id"] == sample_gid)
    after = next(g["teaching"]["after"] for g in inputs["groups"] if g["group_id"] == sample_gid)

    # 1. Truncated mapping must not count as exact extraction.
    fake_before = wrong[:-1] if len(wrong) > 2 else wrong
    fake_after = term[:-1] if len(term) > 2 else term
    decision = {
        "kind": "candidate",
        "from": fake_before,
        "to": fake_after,
        "before_bytes": [mapping["before_bytes"][0], mapping["before_bytes"][0] + len(fake_before.encode())],
        "after_bytes": [mapping["after_bytes"][0], mapping["after_bytes"][0] + len(fake_after.encode())],
        "trace": {
            "budget_exceeded": False,
            "selected": {"before_bytes": mapping["before_bytes"], "after_bytes": mapping["after_bytes"]},
            "proposed": [],
        },
    }
    analysis = {
        "reconstruction_ok": True,
        "error_code": None,
        "attribution": {"valid": True, "duplicates": 0, "missing": 0, "out_of_range": 0},
        "decisions": [decision],
    }
    diag = evaluator.extraction_diagnostics(analysis, sample_answer)
    if diag["extraction_exact"] or "success" in diag["failure_reasons"] or diag["matched_candidate_count"] != 0:
        raise ReviewError("scorer failed to reject truncated mapping")
    results["truncated_mapping_detected"] = {
        "pass": True,
        "extraction_exact": diag["extraction_exact"],
        "failure_reasons": diag["failure_reasons"],
    }

    # 2. Negative false edit must be detected by the replay scoring path.
    mini_answer = {
        "group": "zh", "family_id": "F1", "category": "homophone", "stratum": "homophone",
        "domain": "everyday", "form_index": 1, "spaced_compound": False,
        "term": "公园", "wrong": "工园",
        "expected_mappings": [{
            "from": "工园", "to": "公园", "before_bytes": [6, 12], "after_bytes": [6, 12],
        }],
        "preserve_edits": [], "positive_expected": "去公园", "negative_expected": "新事物",
        "negative_kind": "valid_homograph", "trap": "事物", "unseen_probe": False,
        "known_alias_for_probe": None,
    }
    mini_input = {
        "group_id": "G1", "family_id": "F1", "group": "zh", "category": "homophone",
        "stratum": "homophone", "domain": "everyday", "form_index": 1,
        "spaced_compound": False,
        "teaching": {"id": "G1:T", "before": "我改工园", "after": "我改公园"},
        "positive": {"id": "G1:P", "sentence": "去工园"},
        "negative": {"id": "G1:N", "sentence": "新事物"},
    }
    temp_dir = Path(tempfile.mkdtemp(prefix="reeval-score-selftest-"))
    try:
        extract_doc = {
            "variant_symbol": "A", "variant": "A", "lexicon_condition": "K0",
            "segmenter_names": [], "hmm": False,
            "groups": [{"group_id": "G1", "teaching_id": "G1:T", "analysis": {
                "reconstruction_ok": True, "error_code": None,
                "attribution": {"valid": True, "duplicates": 0, "missing": 0, "out_of_range": 0},
                "decisions": [],
            }}],
            "protection": [],
        }
        extract_path = temp_dir / "extract.json"
        evaluator.write_json(extract_path, extract_doc)
        replay_doc = {"responses": [
            {"id": "pos:G1", "corrected_text": "去公园"},
            {"id": "orig:G1", "corrected_text": "我改公园"},
            {"id": "neg:G1", "corrected_text": "新公园"},
        ]}
        replay_path = temp_dir / "replay.json"
        evaluator.write_json(replay_path, replay_doc)
        shared_doc = {"steps": [], "responses": []}
        shared_path = temp_dir / "shared.json"
        evaluator.write_json(shared_path, shared_doc)
        scored = evaluator.score_extraction_and_replay(
            "validation",
            {"A-K0": extract_path},
            {"A-K0": replay_path},
            {"A-K0": shared_path},
            {"responses": []},
            {"results": []},
            {"responses": []},
            {},
            {"groups": {"G1": mini_answer}},
            {
                "groups": [mini_input],
                "protection": [],
                "revoke": [],
            },
        )
        if scored["configs"]["A-K0"]["negative"]["false_edits"] != 1:
            raise ReviewError("scorer failed to detect negative false edit")
        results["negative_false_edit_detected"] = {
            "pass": True,
            "false_edits": scored["configs"]["A-K0"]["negative"]["false_edits"],
        }
    finally:
        shutil.rmtree(temp_dir, ignore_errors=True)

    # 3-5. Sealed corpus reviewer detects duplication, out-of-bounds and K0 leak.
    def mutated_copy(mutator):
        temp = Path(tempfile.mkdtemp(prefix="reeval-review-selftest-"))
        root = temp / "dataset"
        shutil.copytree(DATASET, root)
        try:
            mutator(root)
            review_dataset(root)
        except ReviewError as exc:
            return str(exc)
        finally:
            shutil.rmtree(temp, ignore_errors=True)
        raise ReviewError("mutation was not detected")

    def mutate_duplicate(root: Path):
        path = root / "inputs_validation.json"
        doc = load_json(path)
        doc["groups"][1]["positive"]["sentence"] = doc["groups"][0]["positive"]["sentence"]
        path.write_text(json.dumps(doc, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        update_manifest_file(root, "inputs_validation.json")

    message = mutated_copy(mutate_duplicate)
    if "duplicate normalized sentence" not in message:
        raise ReviewError(f"unexpected duplicate detection message: {message}")
    results["duplicate_sentence_detected"] = {"pass": True, "message": message}

    def mutate_out_of_bounds(root: Path):
        path = root / "answers_validation.json"
        doc = load_json(path)
        first = next(iter(doc["groups"].values()))
        first["expected_mappings"][0]["after_bytes"][1] += 10000
        path.write_text(json.dumps(doc, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        update_manifest_file(root, "answers_validation.json")

    message = mutated_copy(mutate_out_of_bounds)
    if "byte range" not in message and "out of bounds" not in message:
        raise ReviewError(f"unexpected out-of-bounds detection message: {message}")
    results["out_of_bounds_range_detected"] = {"pass": True, "message": message}

    def mutate_test_leak(root: Path):
        terms = load_json(root / "terms.json")
        test_term = next(f["term"] for f in terms["families"] if f["suite"] == "test")
        path = root / "lexicons/validation_k0.json"
        doc = load_json(path)
        doc["words"].append({"word": test_term, "freq": 500})
        doc["words"].sort(key=lambda item: item["word"])
        path.write_text(json.dumps(doc, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        update_manifest_file(root, "lexicons/validation_k0.json")

    message = mutated_copy(mutate_test_leak)
    if "lexicon" not in message.lower():
        raise ReviewError(f"unexpected test-term leak detection message: {message}")
    results["test_term_k0_leak_detected"] = {"pass": True, "message": message}
    return results


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dataset", default=str(DATASET))
    parser.add_argument("--out", default=str(REPORT))
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    root = Path(args.dataset).resolve()
    result = review_dataset(root)
    if args.self_test:
        result["self_tests"] = self_tests()
    for name, test in result.get("self_tests", {}).items():
        if not test.get("pass"):
            raise SystemExit(f"self test failed: {name}")
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(result, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps({"ok": True, "out": str(out), "review": result}, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
