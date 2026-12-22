"""python3 -m unittest discover scripts"""
import unittest

from run_benchmark import read_log, warnings_for

GOOD_LOG = '''\x1b[2m2026\x1b[0m \x1b[32m INFO\x1b[0m BENCHMARK scene=00ff
 INFO PROFILE window: pixels=100x100 scale=2 focused=false
 INFO BENCHMARK phase=idle elapsed_s=0.000
 INFO PROFILE window: pixels=2560x1440 scale=2 focused=true
 INFO PROFILE window: pixels=2560x1440 scale=2 focused=false
 INFO BENCHMARK complete
'''
GOOD_CONDITIONS = {'power': 'AC Power', 'focused_share': 1.0, 'resolutions': ['2560x1440'], 'compiler_running': False}


class ReadLog(unittest.TestCase):
    def test_reports_conditions_of_the_measured_part_only(self):
        self.assertEqual(read_log(GOOD_LOG),
                         {'scene': '00ff', 'resolutions': ['2560x1440'], 'focused_share': 0.5})

    def test_rejects_a_coloured_error_line(self):
        with self.assertRaisesRegex(RuntimeError, '1 error'):
            read_log(GOOD_LOG + '\x1b[2m2026\x1b[0m \x1b[31mERROR\x1b[0m failed to process shader\n')

    def test_rejects_an_unfinished_route(self):
        with self.assertRaisesRegex(RuntimeError, 'did not finish'):
            read_log(GOOD_LOG.replace('BENCHMARK complete', ''))


class Warnings(unittest.TestCase):
    def test_good_conditions_have_no_warnings(self):
        self.assertEqual(warnings_for(GOOD_CONDITIONS), [])

    def test_battery_is_reported(self):
        self.assertEqual(warnings_for(GOOD_CONDITIONS | {'power': 'Battery Power'}), ['running on battery'])


if __name__ == '__main__':
    unittest.main()
