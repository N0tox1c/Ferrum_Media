"""IMX picture KLV prefix, independent FFmpeg9.1 synthetic MPEG2 4:2:2 oracle."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):
 p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:
 assert sha(Path(v).read_bytes())==h
assert a.ffmpeg_sha=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
assert a.ffprobe_sha=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'
def run(args,b=b''):return subprocess.check_output(args,input=b)
def records(pack):return b''.join(struct.pack('<I',len(b))+b for b in pack)
UL=bytes.fromhex('060e2b34010201010d01030105010100')
cases=[];reject=[]
with TemporaryDirectory() as td:
 d=Path(td)
 for h,rate in [(576,'25'),(480,'30000/1001')]:
  for interlaced in (False,True):
   orig=d/'orig.m2v';cmd=[a.ffmpeg,'-v','error','-y','-f','lavfi','-i',f'testsrc2=s=720x{h}:r={rate}','-frames:v','3','-c:v','mpeg2video','-pix_fmt','yuv422p','-g','1','-b:v','50000k']
   if interlaced:cmd+=['-flags','+ildct+ilme']
   run(cmd+['-f','mpeg2video',str(orig)])
   raw=orig.read_bytes();doc=json.loads(run([a.ffprobe,'-v','error','-f','mpegvideo','-show_packets','-show_streams','-show_data_hash','sha256','-of','json',str(orig)]))
   st=doc['streams'][0];assert st['codec_name']=='mpeg2video' and st['pix_fmt']=='yuv422p' and st['width']==720 and st['height']==h
   assert st['field_order'] in (('tt','bb','tb','bt') if interlaced else ('progressive',))
   pkt=doc['packets'];assert len(pkt)==3 and all('K' in q['flags'] for q in pkt)
   pack=[];pos=0
   for q in pkt:
    n=int(q['size']);b=raw[pos:pos+n];assert sha(b)==q['data_hash'].split(':')[1];pack.append(b);pos+=n
   assert pos==len(raw)
   expected=run([a.ffmpeg,'-v','error','-f','mpegvideo','-i',str(orig),'-map','0:v','-c:v','copy','-bsf:v','imxdump','-f','data','-'])
   out=[];pos=0
   for b in pack:
    q=expected[pos:pos+len(b)+20];assert q[:16]==UL and q[16]==0x83 and int.from_bytes(q[17:20],'big')==len(b) and q[20:]==b
    out.append(q);pos+=len(q)
   assert pos==len(expected)
   actual=run([a.candidate,'imxdump47'],records(pack));assert actual==records(out)
   cases.append([h,rate,interlaced,len(pack),len(raw),sha(actual)])
   if h==576 and not interlaced:
    good=pack[0];ext=good.index(b'\0\0\1\xb5');pic=good.index(b'\0\0\1\0')
    neg={'empty':b'','truncated-record':records([good])[:-1],'already-prefixed':records([out[0]]),'wrong-width':records([good[:4]+b'\x10'+good[5:]]),'wrong-chroma':records([good[:ext+5]+bytes([(good[ext+5]&~6)|2])+good[ext+6:]]),'non-I-picture':records([good[:pic+5]+bytes([(good[pic+5]&~0x38)|0x10])+good[pic+6:]]),'two-pictures':records([good+good]),'missing-last-slice':records([good[:good.rfind(b'\0\0\1')]])}
    for k,v in neg.items():
     r=subprocess.run([a.candidate,'imxdump47'],input=v,capture_output=True);assert r.returncode and not r.stdout,k
     reject.append(k)
print(json.dumps(dict(profile='IMX UL + BER 0x83/24-bit length prefix, strict MPEG2 4:2:2 intra 720x480/576 frame pictures; no D10 conformance or MXF',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
