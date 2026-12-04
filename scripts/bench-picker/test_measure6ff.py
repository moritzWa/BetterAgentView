import unittest
from measure6ff import ascii_lower,measure,completed_truth
class AsciiCaseTest(unittest.TestCase):
 def test_rust_ascii_case_semantics_preserve_unicode(self):
  self.assertEqual(ascii_lower('Σession LEAD Über'),'Σession lead Über')
 def test_unicode_current_answer_not_lost_to_python_casefold(self):
  draws=[dict(t_ms=12,filter='Σession',answered='Σession',complete=True,top=['actual'],selected='actual')]
  truth=completed_truth(draws);result=measure([dict(t_ms=10,state='Σession',end_ms=30)],draws,truth)
  self.assertEqual(result[0]['meaningful_ms'],2);self.assertFalse(result[0]['skipped'])
if __name__=='__main__':unittest.main()
