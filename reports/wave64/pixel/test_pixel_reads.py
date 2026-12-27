"""Generate and validate real pixel shaders, then perturb dump text to check exclusions."""
from pathlib import Path
import subprocess as sp
import tempfile
import unittest
from pixel_reads import survey, RAW

HERE=Path(__file__).resolve().parent


def compile_listing(shader,path):
    binary=path/(shader+'.dxil')
    sp.run(['dxc','-T','ps_6_6','-E','main','-Fo',binary,HERE/(shader+'.hlsl')],check=True)
    sp.run(['dxv',binary],check=True,stdout=sp.PIPE)
    return sp.check_output(['dxc','-dumpbin',binary],text=True)


def extract(text,pattern):
    for line in text.splitlines():
        dst,_,op=line.partition(';')[0].strip().rpartition(' = ')
        if pattern.fullmatch(op):
            yield dst,op


class SurveyTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with tempfile.TemporaryDirectory() as d:
            cls.pixel=compile_listing('census',Path(d))
            cls.heap=compile_listing('heap',Path(d))
        (cls.first,cls.wide),(cls.second,cls.narrow),*_=extract(cls.pixel,RAW)

    def test_pixel(self):
        report=survey(self.pixel)
        self.assertEqual(report['raw_sites'],6)
        self.assertEqual(report['containment'],{'narrow_prefix':1,'interior_static':1})
        self.assertEqual(report['contained_by_source'],{'host_tables':1,'binding':1})
        self.assertEqual(report['excluded'],{'other_properties':1})

    def test_heap(self):
        report=survey(self.heap)
        self.assertEqual(report['raw_sites'],4)
        self.assertEqual(report['contained_by_source'],{'heap':1})
        self.assertEqual(report['excluded'],{'nonuniform_heap':2})

    def test_boundaries(self):
        for line in ('; <label>:45:', 'next:', 'store i32 2, i32* %ptr',
            'br label %next','call void @dx.op.barrier(i32 80, i32 9)',
            'call void @unknown()', 'call void @dx.op.rawBufferStore.i32()',
            '%a = call i32 @dx.op.atomicBinOp.i32()', 'call void @dx.op.discard()'):
            with self.subTest(line=line):
                point='  '+self.second+' = '
                edited=self.pixel.replace(point,line+'\n'+point,1)
                self.assertEqual(survey(edited)['containment'],{'interior_static':1})

    def test_no_opaque_uses(self):
        for var in (self.first,self.second):
            for line in ('%st = extractvalue %dx.types.ResRet.i32 '+var+', 4',
                'call void @opaque(%dx.types.ResRet.i32 '+var+')'):
                with self.subTest(line=line):
                    edited=self.pixel.replace('  ret void',line+'\n  ret void')
                    self.assertEqual(survey(edited)['containment'],{'interior_static':1})

    def test_no_unknown_width_undef_or_alignment(self):
        for part in ('i32 0, i8 1, i32 4','i32 undef, i8 5, i32 4','i32 undef, i8 1, i32 8',
                     'i32 undef, i8 1, i32 2'):
            with self.subTest(part=part):
                edited=self.pixel.replace(self.narrow,self.narrow.replace('i32 undef, i8 1, i32 4',part),1)
                self.assertEqual(survey(edited)['containment'],{'interior_static':1})

    def test_distinct_operand(self):
        kind,h,at,mask,align=RAW.fullmatch(self.narrow).groups()
        for source,target in ((h,'%other'),(at,'%anotherIndex'),('i32 139','i32 140')):
            with self.subTest(target=target):
                edited=self.pixel.replace(self.narrow,self.narrow.replace(source,target),1)
                self.assertEqual(survey(edited)['containment'],{'interior_static':1})

    def test_disjoint_or_wrapping(self):
        for offset in (12,18,32,36,4294967292):
            edited=self.pixel.replace('i32 20, i32 undef, i8 1','i32 '+str(offset)+', i32 undef, i8 1')
            self.assertEqual(survey(edited)['containment'],{'narrow_prefix':1})

    def test_exact_duplicate(self):
        edited=self.pixel.replace(self.narrow,self.wide,1)
        self.assertEqual(survey(edited)['containment'],{'duplicate':1,'interior_static':1})

    def test_float_raw_type_and_mixed_types(self):
        def as_float(text):
            return text.replace('ResRet.i32','ResRet.f32').replace('rawBufferLoad.i32','rawBufferLoad.f32')
        self.assertEqual(survey(as_float(self.pixel)),survey(self.pixel))
        altered=self.pixel.replace(self.narrow,as_float(self.narrow),1)
        altered=altered.replace('ResRet.i32 '+self.second+',','ResRet.f32 '+self.second+',')
        self.assertEqual(survey(altered)['containment'],{'interior_static':1})

    def test_wrong_stage(self):
        with self.assertRaises(ValueError):
            survey(self.pixel.replace('Pixel Shader','Mesh Shader'))


if __name__=='__main__':
    unittest.main()
