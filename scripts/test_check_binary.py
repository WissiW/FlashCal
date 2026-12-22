"""Self-test of the release gate (scripts/check_binary.py): a term is found in every encoding an
exe can hold it in. usage: python scripts/test_check_binary.py"""
import os, sys, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from check_binary import hits

TERM = "Qx7Private"


class Encodings(unittest.TestCase):
    def test_each_encoding_is_found_in_any_case(self):
        for enc in ("ascii", "utf-16-le", "utf-16-be"):
            data = b"\x00MZ padding " + TERM.upper().encode(enc) + b" tail\x00"
            self.assertTrue(hits(data, [TERM]), enc)

    def test_a_clean_exe_passes(self):
        self.assertEqual(hits(b"\x00MZ nothing private here\x00", [TERM]), [])


if __name__ == "__main__":
    unittest.main()
