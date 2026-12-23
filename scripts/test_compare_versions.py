"""python3 -m unittest discover scripts"""
import unittest

from compare_versions import ORDER, compare, comparison_warnings


def runs(*medians, scenes=('a', 'a', 'a', 'a')):
    return {label: {'warnings': [], 'conditions': {'scene': scene, 'power': 'AC Power'},
                    'phases': {'walk': {'p50_ms': median}}}
            for label, median, scene in zip(ORDER, medians, scenes)}


class Compare(unittest.TestCase):
    def verdict(self, *medians):
        return compare(runs(*medians))['walk']['verdict']

    def test_a_change_above_the_noise_is_faster(self):
        self.assertEqual(self.verdict(20.0, 16.0, 16.2, 20.2), 'faster')

    def test_a_change_above_the_noise_is_slower(self):
        self.assertEqual(self.verdict(16.0, 20.0, 20.2, 16.2), 'slower')

    def test_a_change_smaller_than_the_noise_is_not_clear(self):
        self.assertEqual(self.verdict(20.0, 16.0, 19.0, 17.0), 'no clear change')

    def test_a_small_change_is_not_clear_even_when_equal_runs_agree(self):
        self.assertEqual(self.verdict(20.0, 19.4, 19.4, 20.0), 'no clear change')

    def test_a_slow_drift_during_the_comparison_cancels_out(self):
        self.assertEqual(self.verdict(20.0, 21.0, 22.0, 23.0), 'no clear change')


class Warnings(unittest.TestCase):
    def test_a_different_scene_is_reported(self):
        self.assertIn('scene is different', comparison_warnings(runs(1, 1, 1, 1, scenes='abba'))[0])


if __name__ == '__main__':
    unittest.main()
