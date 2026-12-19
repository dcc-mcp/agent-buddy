import unittest

from measure_laser import read_probes, summarize


def row(tick, progress):
    return [tick // 1000, tick, 1, progress, 1, 2, 7]


class LaserTests(unittest.TestCase):
    def test_weighted_rate_excludes_idle_and_resets_but_keeps_slow_frames(self):
        stamps = [1000, 26000, 126000, 801000, 826000, 901000]
        rows = [row(t, p) for t, p in zip(stamps, [0, .2, .2, 0, .5, 0])]
        rows.insert(3, row(201000, -1))
        data = summarize(rows, set(stamps), 0, 1000)
        self.assertEqual(data["fps"], 20)
        self.assertEqual(data["at_least_100ms"], 1)
        self.assertEqual(data["samples"], 6)
        self.assertEqual(len(data["spans"]), 3)

    def test_no_spans_or_single_sample_is_not_zero_fps(self):
        for rows in [[], [row(1000, .1)], [row(1000, -1)], [row(90000, .9)]]:
            self.assertIsNone(summarize(rows, {1000}, 0, 60)["fps"])

    def test_reject_unconfirmed_or_duplicate_rows(self):
        with self.assertRaises(ValueError):
            summarize([row(1000, .1)], set(), 0, 10)
        with self.assertRaises(ValueError):
            summarize([row(1000, .1)] * 2, {1000}, 0, 10)

    def test_pixel_proof_and_closed_queue_required(self):
        line = "8 laser row=42 visible_probes=5 submitted_probes=3 visible=true submit_us=Some(48)"
        end = "9 packets attempted=1 written=1 lost=0 queue_dropped=0 gzip_finished=true"
        self.assertEqual(read_probes([line, end]), {48})
        self.assertEqual(read_probes([line.replace("=3 ", "=2 "), end]), set())
        with self.assertRaises(ValueError):
            read_probes([line, end.replace("lost=0", "lost=1")])
        with self.assertRaises(ValueError):
            read_probes([line])
