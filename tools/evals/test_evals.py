"""Unit tests of the rubric, the gate, and the service.yaml rewrite (no cluster needed)."""

import unittest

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


if __name__ == "__main__":
    unittest.main()
