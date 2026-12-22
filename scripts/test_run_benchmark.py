"""python3 -m unittest discover scripts"""
import pathlib
import tempfile
import unittest
from unittest import mock

import run_benchmark
from run_benchmark import read_log, run_game, summarize, warnings_for

GOOD_LOG = '''\x1b[2m2026\x1b[0m \x1b[32m INFO\x1b[0m BENCHMARK scene=00ff
 INFO BENCHMARK loaded_s=71.5
 INFO BENCHMARK display_hz=120.000
 INFO PROFILE window: pixels=100x100 scale=2 focused=false
 INFO BENCHMARK phase=idle elapsed_s=0.000
 INFO PROFILE window: pixels=2560x1440 scale=2 focused=true
 INFO PROFILE window: pixels=2560x1440 scale=2 focused=false
 INFO BENCHMARK complete
'''
GOOD_CONDITIONS = {'power': 'AC Power', 'focused_share': 1.0, 'resolutions': ['2560x1440'],
                   'display_hz': [120.0], 'compiler_ran': False}


class ReadLog(unittest.TestCase):
    def test_reports_conditions_of_the_measured_part_only(self):
        self.assertEqual(read_log(GOOD_LOG),
                         {'scene': '00ff', 'load_s': 71.5, 'display_hz': [120.0], 'resolutions': ['2560x1440'], 'focused_share': 0.5})

    def test_rejects_a_coloured_error_line(self):
        with self.assertRaisesRegex(RuntimeError, '1 error'):
            read_log(GOOD_LOG + '\x1b[2m2026\x1b[0m \x1b[31mERROR\x1b[0m failed to process shader\n')

    def test_rejects_an_unfinished_route(self):
        with self.assertRaisesRegex(RuntimeError, 'did not finish'):
            read_log(GOOD_LOG.replace('BENCHMARK complete', ''))


class Warnings(unittest.TestCase):
    def test_good_conditions_have_no_warnings(self):
        self.assertEqual(warnings_for(GOOD_CONDITIONS, {'walk': {'mean_ms': 11.2}}), [])

    def test_a_phase_at_the_display_interval_is_reported(self):
        self.assertIn('limited by the display: idle',
                      warnings_for(GOOD_CONDITIONS, {'idle': {'mean_ms': 8.40}, 'walk': {'mean_ms': 11.2}})[0])

    def test_an_offscreen_run_is_never_display_limited(self):
        offscreen = GOOD_CONDITIONS | {'focused_share': None, 'resolutions': []}
        self.assertEqual(warnings_for(offscreen, {'idle': {'mean_ms': 8.40}}), [])

    def test_battery_is_reported(self):
        self.assertEqual(warnings_for(GOOD_CONDITIONS | {'power': 'Battery Power'}, {}), ['running on battery'])


class Summarize(unittest.TestCase):
    def summary(self, phases):
        with tempfile.TemporaryDirectory() as folder:
            path = pathlib.Path(folder) / 'run.csv'
            path.write_text('elapsed_s,frame_ms,phase,x,y,z,queued,chunks\n' + ''.join(
                f'0,{ms},{phase},0,0,0,{queued},100\n'
                for phase in phases for ms, queued in [(40, 9), (10, 5), (20, 7), (10, 3)]))
            return summarize(path)

    def test_reports_backlog_and_stutter_in_time_order(self):
        walk = self.summary(['idle', 'walk', 'turn', 'return'])['walk']
        self.assertEqual((walk['queued_max'], walk['queued_end'], walk['over_16_7_ms_share'], walk['max_ms']),
                         (9, 3, 0.5, 40))

    def test_rejects_missing_phases(self):
        with self.assertRaisesRegex(RuntimeError, 'incomplete'):
            self.summary(['idle', 'walk'])


class RunGame(unittest.TestCase):
    def test_reports_exit_code_and_memory(self):
        with mock.patch.object(run_benchmark, 'pids_of', return_value=set()):
            exit_code, peak_memory, _ = run_game(['sh', '-c', 'exit 3'], 10)
        self.assertEqual((exit_code, peak_memory > 0), (3, True))

    def test_rejects_a_game_that_starts_during_the_run(self):
        with mock.patch.object(run_benchmark, 'pids_of', side_effect=[set(), {1}]):
            with self.assertRaisesRegex(RuntimeError, 'started during'):
                run_game(['sleep', '30'], 10)


if __name__ == '__main__':
    unittest.main()
