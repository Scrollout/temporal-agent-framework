"""Unit tests of the rubric, the gate, and the service.yaml rewrite (no cluster needed)."""

import os
import tempfile
import unittest
from unittest import mock

import evals

RESULTS = {
    "meta": {"environment": "dev", "date": "2026-12-10", "commit": "abc1234"},
    "idle": {
        "control-api": {"memory_mib_max": 18.0, "cpu_millicores_max": 1.0},
        "agent-runtime": {"memory_mib_max": 11.0, "cpu_millicores_max": 2.4},
        "credential-broker": {"memory_mib_max": 9.0, "cpu_millicores_max": 1.0},
    },
    "time_to_first_output_ms": {"p90": 2100.0},
    "stop_latency_ms": {"p90": 180.0},
    "run_memory": {"per_run_mib": 301.0},
}


def budgets_from(results):
    vals = evals.measured_values(results)
    return {s: {k: evals.budget_for(k, v) for k, v in kv.items()} for s, kv in vals.items()}


class Rubric(unittest.TestCase):
    def test_headroom_rounds_up_to_the_step(self):
        self.assertEqual(evals.budget_for("run_memory_mib", 301.0), 384)  # 376.25 -> 384
        self.assertEqual(evals.budget_for("time_to_first_output_ms", 2100.0), 3200)  # 3150
        self.assertEqual(evals.budget_for("idle_memory_mib", 18.0), 24)  # 22.5 -> 24

    def test_floor_applies_to_small_values(self):
        self.assertEqual(evals.budget_for("idle_cpu_millicores", 1.0), 10)
        self.assertEqual(evals.budget_for("stop_latency_ms", 180.0), 500)
        self.assertEqual(evals.budget_for("idle_memory_mib", 9.0), 16)

    def test_percentile_is_nearest_rank(self):
        self.assertEqual(evals.percentile([5, 1, 4, 2, 3], 90), 5)
        self.assertEqual(evals.percentile([5, 1, 4, 2, 3], 50), 3)


class Gate(unittest.TestCase):
    def test_baseline_passes_its_own_budgets(self):
        self.assertEqual(evals.check(RESULTS, budgets_from(RESULTS)), [])

    def test_regression_beyond_tolerance_fails(self):
        worse = {**RESULTS, "run_memory": {"per_run_mib": 400.0}}
        failures = evals.check(worse, budgets_from(RESULTS))
        self.assertEqual(len(failures), 1)
        self.assertIn("agent-runtime.run_memory_mib", failures[0])

    def test_change_within_tolerance_passes(self):
        slower = {**RESULTS, "time_to_first_output_ms": {"p90": 3000.0}}
        self.assertEqual(evals.check(slower, budgets_from(RESULTS)), [])

    def test_run_memory_uses_the_larger_of_node_delta_and_vm_rss(self):
        with_vm = {**RESULTS, "run_memory": {"per_run_mib": 301.0, "vm_rss_per_run_mib": 500.0}}
        self.assertEqual(evals.measured_values(with_vm)["agent-runtime"]["run_memory_mib"], 500.0)

    def test_missing_budget_fails(self):
        budgets = budgets_from(RESULTS)
        budgets["control-api"]["stop_latency_ms"] = None
        self.assertIn("no budget", evals.check(RESULTS, budgets)[0])


class ServiceYaml(unittest.TestCase):
    TEXT = (
        "owner: x\n"
        "budgets:\n"
        "  # old comment\n"
        "  memory_mib: null\n"
        "dependencies:\n"
        "  - temporal\n"
    )

    def test_replace_keeps_the_other_keys(self):
        block = evals.render_budgets(
            "credential-broker", {"idle_memory_mib": 16, "idle_cpu_millicores": 10}, "src"
        )
        out = evals.replace_budgets_block(self.TEXT, block)
        self.assertTrue(out.startswith("owner: x\nbudgets:\n"))
        self.assertIn("  idle_memory_mib: 16\n  idle_cpu_millicores: 10\ndependencies:\n", out)
        self.assertNotIn("old comment", out)
        self.assertTrue(out.endswith("  - temporal\n"))

    def test_units(self):
        self.assertAlmostEqual(evals.parse_mem("10240Ki"), 10.0)
        self.assertAlmostEqual(evals.parse_cpu("2500000n"), 2.5)
        self.assertAlmostEqual(evals.parse_cpu("1"), 1000.0)


def env_results(env, **over):
    r = {**RESULTS, "meta": {**RESULTS["meta"], "environment": env}}
    r.update(over)
    return r


class PerEnvironment(unittest.TestCase):
    def test_result_and_baseline_paths_are_per_environment(self):
        self.assertEqual(evals.results_path("test", "latest"), evals.RESULTS_DIR / "test-latest.json")
        self.assertEqual(evals.results_path("dev", "baseline"), evals.RESULTS_DIR / "dev-baseline.json")

    def test_environment_is_checked_against_its_own_baseline(self):
        # Within the dev budgets, but above the budget from the faster test baseline.
        base = env_results("test", time_to_first_output_ms={"p90": 1000.0})  # budget 1500
        slow = env_results("test", time_to_first_output_ms={"p90": 2000.0})
        failures = evals.check_environment("test", slow, base, budgets_from(RESULTS))
        self.assertEqual(len(failures), 1)
        self.assertIn("control-api.time_to_first_output_ms", failures[0])

    def test_other_environment_ignores_service_yaml(self):
        base = env_results("test", time_to_first_output_ms={"p90": 9000.0})
        self.assertEqual(evals.check_environment("test", base, base, budgets_from(RESULTS)), [])

    def test_result_of_another_environment_fails(self):
        failures = evals.check_environment("test", env_results("dev"), env_results("test"), {})
        self.assertTrue(any("environment" in f for f in failures))

    def test_baseline_of_another_environment_fails(self):
        failures = evals.check_environment("test", env_results("test"), env_results("dev"), {})
        self.assertTrue(any("baseline" in f for f in failures))

    def test_missing_baseline_fails(self):
        failures = evals.check_environment("test", env_results("test"), None, {})
        self.assertEqual(len(failures), 1)
        self.assertIn("no baseline", failures[0])

    def test_different_method_fails(self):
        with_vm = env_results("test", run_memory={"per_run_mib": 301.0, "vm_rss_per_run_mib": 320.0})
        failures = evals.check_environment("test", env_results("test"), with_vm, {})
        self.assertTrue(any("--node-exec" in f for f in failures))

    def test_reference_environment_uses_service_yaml_from_its_baseline(self):
        dev = env_results("dev")
        self.assertEqual(evals.check_environment("dev", dev, dev, budgets_from(dev)), [])

    def test_reference_service_yaml_that_differs_from_the_baseline_fails(self):
        dev = env_results("dev")
        budgets = budgets_from(dev)
        budgets["agent-runtime"]["run_memory_mib"] = 9999
        failures = evals.check_environment("dev", dev, dev, budgets)
        self.assertEqual(len(failures), 1)
        self.assertIn("task evals:budgets", failures[0])

    def test_prod_is_never_measured(self):
        for cmd in ("measure", "gate", "wait-deployed"):
            with self.subTest(cmd=cmd):
                self.assertEqual(evals.main([cmd, "--context", "x", "--environment", "prod"]), 2)

    def test_environment_is_required_to_measure(self):
        with mock.patch.dict(os.environ, {"EVAL_ENVIRONMENT": ""}):
            self.assertEqual(evals.main(["measure", "--context", "x"]), 2)


def deployment(ref, generation=2, observed=2, replicas=1, updated=1, available=1, total=1):
    return {
        "metadata": {"generation": generation},
        "spec": {"replicas": replicas, "template": {"spec": {"containers": [{"name": "c", "image": ref}]}}},
        "status": {"observedGeneration": observed, "updatedReplicas": updated,
                   "availableReplicas": available, "replicas": total},
    }


class Deployed(unittest.TestCase):
    REF = "ghcr.io/o/control-api@sha256:" + "a" * 64

    def test_expected_images_come_from_the_test_overlays(self):
        images = evals.expected_images("test")
        self.assertEqual(set(images), {*evals.DEPLOYED, "agent-runner"})
        for name, ref in images.items():
            self.assertRegex(ref, rf"^\S+/{name}@sha256:[0-9a-f]{{64}}$")

    def test_rolled_out_deployment_is_ready(self):
        self.assertIsNone(evals.rollout_pending(deployment(self.REF), self.REF))

    def test_other_image_is_pending(self):
        self.assertIn("image", evals.rollout_pending(deployment("x@sha256:" + "b" * 64), self.REF))

    def test_unfinished_rollout_is_pending(self):
        for kw in ({"observed": 1}, {"updated": 0}, {"available": 0}, {"total": 2}):
            with self.subTest(**kw):
                self.assertIsNotNone(evals.rollout_pending(deployment(self.REF, **kw), self.REF))


class FirstOutput(unittest.TestCase):
    """The warm-up run (cold image pull after a promotion) is not counted in the time to first output."""

    def test_warmup_run_is_not_counted(self):
        delays = iter([18.0, 6.0, 5.0, 4.0])   # seconds to the first chunk; the first run pulls the image
        clock = {"now": 0.0}

        class Stream:
            def __init__(self, api, run_id, timeout):
                self.first_chunk, self.error, self.states = None, None, []

            def start(self):
                pass

            def join(self, timeout):
                self.first_chunk = clock["now"] + next(delays)

        stack = mock.Mock(api="http://api", timeout=60)
        stack.wait_final.return_value = "completed"
        with mock.patch.object(evals, "EventStream", Stream), \
                mock.patch.object(evals.time, "monotonic", lambda: clock["now"]), \
                mock.patch.object(evals, "log"):
            result = evals.measure_ttfo(stack, 3, warmup=1)
        self.assertEqual(stack.start.call_count, 4)
        self.assertEqual(result["samples"], [6000.0, 5000.0, 4000.0])
        self.assertEqual(result["max"], 6000.0)



class RunIdsOut(unittest.TestCase):
    """verify:runtime in test checks only the runs that the gate started (spec 002 FR-022a, T058)."""

    def test_run_ids_are_written_even_if_a_measure_fails(self):
        with tempfile.TemporaryDirectory() as d:
            out = os.path.join(d, "gate-run-ids")
            stack = mock.Mock(run_ids=["run-a", "run-b"])
            args = mock.Mock(context="k3s-ci", environment="test", run_ids_out=out, idle_samples=1)
            with mock.patch.object(evals, "Stack", return_value=stack), \
                    mock.patch.object(evals, "measure_idle", side_effect=RuntimeError("boom")), \
                    mock.patch.object(evals, "log"):
                with self.assertRaises(RuntimeError):
                    evals.cmd_measure(args)
            with open(out, encoding="utf-8") as f:
                self.assertEqual(f.read(), "run-a\nrun-b\n")
            stack.close.assert_called_once()

    def test_no_file_without_the_option(self):
        stack = mock.Mock(run_ids=["run-a"])
        args = mock.Mock(context="k3s-ci", environment="test", run_ids_out=None, idle_samples=1)
        with mock.patch.object(evals, "Stack", return_value=stack), \
                mock.patch.object(evals, "measure_idle", side_effect=RuntimeError("boom")), \
                mock.patch.object(evals, "write_run_ids") as write, \
                mock.patch.object(evals, "log"):
            with self.assertRaises(RuntimeError):
                evals.cmd_measure(args)
        write.assert_not_called()


class HttpUrlTest(unittest.TestCase):
    def test_accepts_only_http_and_https(self):
        self.assertEqual(evals.http_url("http://127.0.0.1:8080/v1/runs"), "http://127.0.0.1:8080/v1/runs")
        self.assertEqual(evals.http_url("https://example.test/"), "https://example.test/")
        for bad in ("file:///etc/passwd", "ftp://example.test/", "127.0.0.1:8080"):
            with self.assertRaises(ValueError):
                evals.http_url(bad)

if __name__ == "__main__":
    unittest.main()
