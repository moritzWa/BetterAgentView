import unittest
from measure_next import measure
class Measurement(unittest.TestCase):
    def test_echo_stale_empty_and_later_visit(self):
        keys=[dict(state="arch",t_ms=100),dict(state="archi",t_ms=160,end_ms=200)]
        def f(t,q,a,top,complete=False,selected=None):
            return dict(t_ms=t,filter=q,answered=a,top=top,complete=complete,selected=selected)
        draws=[f(102,"arch","arc",["stale"]),f(105,"arch","arch",[]),f(120,"arch","arch",["id1"]),
               f(130,"arch","arch",["id2"],selected="id2"),f(170,"archi","archi",[]),f(210,"archi","archi",["later"])]
        r=measure(keys,draws,{"arch":["id2"],"archi":["later"]})
        self.assertEqual((r[0]["echo_ms"],r[0]["meaningful_ms"]),(2,20))
        self.assertEqual(r[0]["replacements"],3) # stale -> empty -> result -> replacement all count
        self.assertIsNone(r[1]["meaningful_ms"])
    def test_empty_requires_complete(self):
        d=[dict(t_ms=11,filter="zzq",answered="zzq",top=[],complete=False),
           dict(t_ms=19,filter="zzq",answered="zzq",top=[],complete=True)]
        self.assertEqual(measure([dict(state="zzq",t_ms=10)],d,{"zzq":[]})[0]["meaningful_ms"],9)
    def test_missing_truth_fails(self):
        with self.assertRaises(KeyError): measure([dict(state="abc",t_ms=0)],[],{})
if __name__=="__main__": unittest.main()
